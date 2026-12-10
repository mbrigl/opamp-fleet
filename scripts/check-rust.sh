#!/usr/bin/env bash
#
# Builds, tests and lints the Cargo workspace: the commands of README.md → "Build, Test & Run",
# with the lockfile held as it is (DEV-ten-crates-drivers-apart §15). scripts/check-all.sh runs it as the local
# gate, and the 'rust' job of .github/workflows/checks.yml runs it in CI, so the build and the
# tests are part of what a push and a merge wait for (AGENTS.md §5).
#
# The opamp-connect crate is linted once per feature as well: inside the workspace Cargo builds it
# with every feature any crate asks for, so only a build of each feature on its own shows that it
# stands alone (DEV-ten-crates-drivers-apart §3); opamp has no feature, and the workspace's lint
# is its lint. So is fleet-pki, with no feature, with `issue`,
# with `post-quantum` and with both, fleet-tls, with no feature, with `client`, with
# `post-quantum` and with both, and fleet-transport, with no feature, with `response`, with
# `client` and with `server` (DEV-ten-crates-drivers-apart §3). opamp-connect and fleet-transport
# have no `post-quantum` feature (DEV-post-quantum-in-tls-pki §2).
#
# The Client links no issuing code (DEV-ten-crates-drivers-apart §24): the normal dependency
# graph of fleet-agent, read for that package alone with every feature of it on, must not turn on
# `issue` of fleet-pki. A build of several packages unifies their features, and the Client's tests
# turn `issue` on, so only the graph of the one package shows what its release build links. The
# check runs in every scope.
#
# opamp-connect links no certificate code (DEV-ten-crates-drivers-apart §25, §26): the normal
# dependency graph of opamp-connect, read for that package alone with `client` and `server`, must
# not name fleet-pki, which fleet-tls names only behind its own `post-quantum`, a feature no crate
# of that graph turns on. The graph must name its root, or the check fails as one that cannot run.
# The check runs in every scope.
#
# A build of fleet-transport without a feature has no dependency
# (DEV-ten-crates-drivers-apart §29): the normal and build dependency graph of fleet-transport
# alone, with its default features, none, must name fleet-transport and nothing else. The graph
# is read on its own, so a failing 'cargo tree' fails the run, and a graph that does not name
# fleet-transport fails as one that cannot run. The check runs in every scope.
#
# fleet-agent is linted without any wrapped Supervisor kind and with each one alone, and tested
# without any: the default build carries every kind, so only these show that a build leaving one
# out still compiles and refuses the kind as unknown (CLT-plugins-act-through-the-core §14). Where
# fleet-agent declares no kind, the build without any is the default pass's, so neither runs
# (DEV-local-pq-tests-what-differs §6).
#
# ML-DSA-65 and the ML-KEM-768 of the hybrid TLS key exchange are only in a build with the
# `post-quantum` feature, off by default (PKG-signatures-hybrid-ml-dsa §14,
# SEC-key-exchange-hybrid-ml-kem §7). So the dependency graph of the default build is held to name
# neither `ml-dsa` nor `libcrux-ml-kem`, and that of the build with the feature to name both; and
# the workspace is built, tested and linted both ways: once as it stands, and once with the feature
# of fleet-pki and fleet-tls. fleet-core, fleet-transport and opamp-connect have none, and
# fleet-agent, fleet-server and fleet-tools name their own in no code: they decide by the run-time
# answers of fleet-pki and fleet-tls (DEV-post-quantum-in-tls-pki §2, §5).
#
# The products' development dependencies turn on `post-quantum` of fleet-pki and of fleet-tls, so
# the default pass tests both with the feature, as every test build of the workspace does. Where
# fleet-pki is in scope, its tests and doctests run once more without the feature, with `issue`,
# and where fleet-tls is, its own with `client`, so their default code is tested too
# (DEV-post-quantum-in-tls-pki §6).
#
# The fuzz targets of fuzz/ are a workspace of their own, so --workspace never compiles them. They
# are checked here on the stable toolchain, into the workspace's target directory, so a change to a
# function a target calls fails the required checks and not only the Fuzz workflow (specification
# Q-2, DEV-ten-crates-drivers-apart §15). The check compiles libFuzzer's C++ sources, which needs a C++ compiler;
# the fuzzing itself needs nightly and runs in .github/workflows/fuzz.yml.
#
# The structural tests run first, so a change they refuse fails before the workspace's build. A
# structural test is a file of crates/*/tests/ whose first line begins `//! Structural:`. A test
# file there that names "CARGO_MANIFEST_DIR" reads the tree, so it carries that mark or a line
# `//! Not structural: <reason>`; one with neither fails the run before any build.
#
# With --changed, which scripts/check-all.sh passes in its own changed mode, the run covers the
# affected crates only (DEV-local-pq-tests-what-differs): the crates the branch changed, against
# the merge base with origin/main, else main, untracked files included, and every workspace crate
# that depends on one of them by a normal, build or development dependency, transitively, read from
# 'cargo tree'. A crate is changed by a path in its directory, or by a file outside it that one of
# its sources compiles in through include_str! or include_bytes!. The default pass builds, tests and
# lints the affected crates, and the post-quantum pass those of them it names. The lints of
# opamp-connect per feature, the lints of fleet-agent per kind with its test without
# any, the lints of fleet-pki, of fleet-tls and of fleet-transport per feature, the tests of fleet-pki
# and of fleet-tls without `post-quantum`, and the token tests of fleet-server and of fleet-tools run
# where that crate is affected. The fuzz targets are checked
# where fuzz/ changed or an affected crate is one fuzz/Cargo.toml depends on. The structural tests,
# the other tests that read the tree where their crate is not affected (the default pass runs them
# where it is), the refusal of an unmarked one, the dependency-graph checks of the post-quantum
# feature, the checks of the Client's link to issuing code, of opamp-connect's link to fleet-pki and of
# fleet-transport's dependencies, and the format check run in every scope. A change to the root
# Cargo.toml, Cargo.lock, rust-toolchain.toml, a file under .cargo/, this script or a library it
# sources runs the whole workspace, as does a run on main or without a merge base. The first line
# names the affected crates, or why the run is whole. CI runs the script without --changed, so the
# whole workspace, on every pull request. scripts/lib/scope.sh reads the changed paths, the graph
# and the changed crates, as scripts/check-release-build.sh reads them.
#
# With --changed, the post-quantum pass tests what the feature changes
# (DEV-local-pq-tests-what-differs §11): every test of fleet-pki and fleet-tls,
# and in the other crates the tests that 'cargo nextest list' of the build with the feature names
# and that of the default build does not. It runs the doctests of its whole selection, as
# DEV-tests-run-by-nextest §2 asks of each pass. It prints how many. Without --changed it runs every test, as CI does.
#
# The tests of both passes run under cargo-nextest, without a retry, and their doctests under
# 'cargo test --doc'; .config/nextest.toml declares the serial group DEV-tests-run-by-nextest
# names, empty while no test needs it. The other runs of 'cargo test' stay as they are.
#
# Needs the Rust toolchain of rust-toolchain.toml, cargo-nextest at the version the Dev Container
# pins, and SoftHSM2 for the tests of the keys on a token; the Dev Container provides all three.
#
# Usage:
#     scripts/check-rust.sh [--root <dir>] [--changed]
# Exit code 0 when everything passes; the first failing command ends the run.
# It exits 2 on an argument it does not read or a root that is no directory.

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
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
# (DEV-tests-run-by-nextest §6). The version is the one the Dev Container and the 'rust' job pin.
if ! cargo nextest --version >/dev/null 2>&1; then
  echo "cargo-nextest is required (DEV-tests-run-by-nextest):" \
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
# The tests on the stores run in scripts/check-store.sh, which runs the whole library and the
# integration tests that open them, and the G-20 tests in scripts/check-g20.sh. Run here as well,
# they would run twice, and two test processes on one database open twice the schemas each caps
# itself at. So the workspace's tests run without the variables that name a store or the G-20
# stack, and their tests on them skip. A store's variables are dropped by their prefix, so one
# added later is dropped too.
unnamed=(-u FLEET_G20_STACK)
for name in "${!FLEET_TEST_POSTGRES_@}" "${!FLEET_TEST_S3_@}"; do unnamed+=(-u "$name"); done
# In a scope, the other tests that read the tree run too, one run each with the workspace's
# features as the structural ones: a change outside every crate may break them. One whose crate is
# affected runs in the test run of the default pass below, so not here as well
# (DEV-local-pq-tests-what-differs §7).
if ((scoped)); then
  for file in ${readers[@]+"${readers[@]}"}; do
    in_scope "${NAME_OF[${file%/tests/*}]}" && continue
    env "${unnamed[@]}" cargo test --workspace --locked --test "$(basename "$file" .rs)"
  done
fi
# The crates of the default pass: the workspace, or in a scope the affected crates, which may be
# none.
sel=(--workspace)
if ((scoped)); then
  sel=()
  for c in ${AFFECTED[@]+"${AFFECTED[@]}"}; do sel+=(-p "$c"); done
fi
# The crates of the post-quantum pass, and the feature of each, as Cargo takes them at the
# workspace root. fleet-agent, fleet-server and fleet-tools keep a feature that only forwards to
# fleet-pki and fleet-tls, and name it in no code, so their tests are those of the default pass
# (DEV-post-quantum-in-tls-pki §2, §3).
pq_crates=(fleet-pki fleet-tls)
pq_features="$(printf '%s/post-quantum,' "${pq_crates[@]}")"
pq_features="${pq_features%,}"
pq_packs=()
for c in "${pq_crates[@]}"; do pq_packs+=(-p "$c"); done
graph_features="$pq_features"
# In a scope, the post-quantum pass covers the affected crates of that list, in the order of the
# members; a crate outside it, such as fleet-util, has no such pass.
# It turns the feature on in each crate of the list that those crates depend on directly as well,
# development dependencies included, as the whole run does. Cargo takes a feature of no crate
# further away, and a dependency of a dependency takes it through its parent's feature.
pq_sel=(--workspace)
if ((scoped)); then
  declare -A declares=() built=()
  pq_sel=() pq_packs=()
  for member in "${members[@]}"; do
    c="${NAME_OF[$member]}"
    [[ " ${pq_crates[*]} " == *" $c "* ]] || continue
    declares[$c]=1
    if in_scope "$c"; then pq_packs+=(-p "$c") built[$c]=1; fi
  done
  for c in "${!built[@]}"; do
    for dep in ${DEPS_OF[$c]-}; do built[$dep]=1; done
  done
  pq_features=""
  for member in "${members[@]}"; do
    c="${NAME_OF[$member]}"
    if [[ -v "declares[$c]" && -v "built[$c]" ]]; then pq_features+="$c/post-quantum,"; fi
  done
  pq_features="${pq_features%,}"
  pq_sel=(${pq_packs[@]+"${pq_packs[@]}"})
fi
if ((${#sel[@]})); then cargo build "${sel[@]}" --locked; fi
# What every target of the workspace links, build scripts included, development dependencies not.
# Read whole, not piped into 'grep -q': under pipefail a match that ends grep early can fail the
# pipe and read as no match.
linked() {
  cargo tree --workspace --locked -e normal,build --target all --prefix none "$@" | awk '{ print $1 }'
}
default_graph="$(linked)"
pq_graph="$(linked --features "$graph_features")"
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
# The Client's normal graph, each line a package and the features Cargo resolved for it there.
# Read on its own, so a failing 'cargo tree' fails the run instead of reading as no fleet-pki.
if ! client_graph="$(cargo tree -p fleet-agent --locked -e normal --target all --all-features \
  --prefix none --format '{p} [{f}]')"; then
  echo "'cargo tree -p fleet-agent' failed, so the check that the Client links no issuing code" \
    "(DEV-ten-crates-drivers-apart §24) cannot run" >&2
  exit 1
fi
# A graph that does not name its root is no graph of the Client, and proves nothing.
if ! grep -qE '^fleet-agent ' <<< "$client_graph"; then
  echo "'cargo tree -p fleet-agent' printed no graph of fleet-agent, so the check that the Client" \
    "links no issuing code (DEV-ten-crates-drivers-apart §24) cannot run" >&2
  exit 1
fi
client_pki="$(grep -E '^fleet-pki ' <<< "$client_graph" || true)"
if grep -qE '\[([^]]*,)?issue(,[^]]*)?\]' <<< "$client_pki"; then
  echo "the Client links issuing code: the normal dependency graph of fleet-agent turns on" \
    "'issue' of fleet-pki, which only its tests may (DEV-ten-crates-drivers-apart §24);" \
    "'cargo tree -p fleet-agent -e normal,features -i fleet-pki' shows the path" >&2
  exit 1
fi
# The Client reads no proxy setting of the platform: reqwest's 'system-proxy', and the
# 'client-proxy-system' of hyper-util it turns on, stay off (CLT-proxy-tunnel-in-fleet-transport §8).
if ! grep -qE '^reqwest ' <<< "$client_graph"; then
  echo "'cargo tree -p fleet-agent' printed no reqwest, so the check that the Client reads no" \
    "proxy setting of the platform (CLT-proxy-tunnel-in-fleet-transport §8) cannot run" >&2
  exit 1
fi
client_http="$(grep -E '^(reqwest|hyper-util) ' <<< "$client_graph" || true)"
if grep -qE '\[([^]]*,)?(system-proxy|client-proxy-system)(,[^]]*)?\]' <<< "$client_http"; then
  echo "the Client reads the platform's proxy settings: the normal dependency graph of" \
    "fleet-agent turns on 'system-proxy' of reqwest or 'client-proxy-system' of hyper-util" \
    "(CLT-proxy-tunnel-in-fleet-transport §8); 'cargo tree -p fleet-agent -e normal,features" \
    "-i reqwest' shows the path" >&2
  exit 1
fi
# opamp-connect's normal graph with both sides, each line a package.
# Read on its own, so a failing 'cargo tree' fails the run instead of reading as no fleet-pki.
if ! opamp_graph="$(cargo tree -p opamp-connect --locked -e normal --target all --no-default-features \
  --features client,server --prefix none --format '{p}')"; then
  echo "'cargo tree -p opamp-connect' failed, so the check that opamp-connect links no fleet-pki" \
    "(DEV-ten-crates-drivers-apart §25) cannot run" >&2
  exit 1
fi
# A graph that names neither opamp-connect nor its fleet-tls is no graph of opamp-connect, and
# proves nothing.
if ! grep -qE '^opamp-connect ' <<< "$opamp_graph" || ! grep -qE '^fleet-tls ' <<< "$opamp_graph"; then
  echo "'cargo tree -p opamp-connect' printed no graph that names opamp-connect and fleet-tls, so" \
    "the check that opamp-connect links no fleet-pki (DEV-ten-crates-drivers-apart §25)" \
    "cannot run" >&2
  exit 1
fi
if grep -qE '^fleet-pki ' <<< "$opamp_graph"; then
  echo "opamp-connect links fleet-pki: the normal dependency graph of opamp-connect with client" \
    "and server names it, which fleet-tls takes only behind its own post-quantum" \
    "(DEV-ten-crates-drivers-apart §25, §26); 'cargo tree -p opamp-connect" \
    "-e normal,features --no-default-features --features client,server -i fleet-pki' shows the" \
    "path" >&2
  exit 1
fi
# fleet-transport's graph without a feature, each line a package. Read on its own, so a failing
# 'cargo tree' fails the run instead of reading as a graph without a dependency.
if ! transport_graph="$(cargo tree -p fleet-transport --locked -e normal,build --target all \
  --prefix none --format '{p}')"; then
  echo "'cargo tree -p fleet-transport' failed, so the check that a build of fleet-transport" \
    "without a feature has no dependency (DEV-ten-crates-drivers-apart §29) cannot run" >&2
  exit 1
fi
# A graph that does not name its root is no graph of fleet-transport, and proves nothing.
if ! grep -qE '^fleet-transport ' <<< "$transport_graph"; then
  echo "'cargo tree -p fleet-transport' printed no graph of fleet-transport, so the check that a" \
    "build of it without a feature has no dependency (DEV-ten-crates-drivers-apart §29)" \
    "cannot run" >&2
  exit 1
fi
transport_deps="$(grep -vE '^fleet-transport ' <<< "$transport_graph" || true)"
if [[ -n "$transport_deps" ]]; then
  echo "a build of fleet-transport without a feature has a dependency, which" \
    "DEV-ten-crates-drivers-apart §29 forbids: $(tr '\n' ' ' <<< "$transport_deps");" \
    "'cargo tree -p fleet-transport -e normal,build,features' shows why" >&2
  exit 1
fi
if ((${#pq_sel[@]})); then cargo build "${pq_sel[@]}" --locked --features "$pq_features"; fi
# The tests of each pass run under cargo-nextest, a process per test, without a retry, and the
# doctests, which it does not run, under 'cargo test --doc' on the same selection
# (DEV-tests-run-by-nextest §1 to §3). .config/nextest.toml declares the serial group of §4,
# empty while no test needs it. 'cargo test --doc' refuses a selection without a library, such as fleet-tools
# alone, which has no doctest to run.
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
  if with_library "${sel[@]}"; then env "${unnamed[@]}" cargo test "${sel[@]}" --locked --doc; fi
fi
# fleet-pki and fleet-tls without `post-quantum`, which the products' development dependencies turn
# on in every test build of the workspace: each package alone, so nothing unifies the feature on
# (DEV-post-quantum-in-tls-pki §6).
if in_scope fleet-pki; then
  env "${unnamed[@]}" cargo nextest run -p fleet-pki --locked --no-default-features --features issue \
    --retries 0
  env "${unnamed[@]}" cargo test -p fleet-pki --locked --no-default-features --features issue --doc
fi
if in_scope fleet-tls; then
  env "${unnamed[@]}" cargo nextest run -p fleet-tls --locked --no-default-features --features client \
    --retries 0
  env "${unnamed[@]}" cargo test -p fleet-tls --locked --no-default-features --features client --doc
fi
# With --changed, the post-quantum pass tests what the feature changes
# (DEV-local-pq-tests-what-differs §11): every test and doctest of the crates whose cryptography and
# handshake it changes, and in the other crates the tests the build with the feature lists alone;
# while the pass holds fleet-pki and fleet-tls alone, there is no other crate, and the list of the
# default build is not read. Each list is read with the selection of its own pass, so it shares that pass's build. Without
# --changed, as CI runs it, the pass runs every test.
pq_crypto=(fleet-pki fleet-tls)
if ((${#pq_packs[@]})) && ((changed_mode)); then
  crypto_packs=() others=()
  for arg in "${pq_packs[@]}"; do
    [[ "$arg" == -p ]] && continue
    if [[ " ${pq_crypto[*]} " == *" $arg "* ]]; then
      crypto_packs+=(-p "$arg")
    else
      others+=("$arg")
    fi
  done
  pq_list="$(cargo nextest list "${pq_packs[@]}" --locked --features "$pq_features" -T oneline)"
  default_list=""
  if ((${#others[@]})); then
    default_list="$(cargo nextest list "${sel[@]}" --locked -T oneline)"
  fi
  # An empty list, read where the pass holds crates of the cryptography alone, is no line: an
  # empty key is no subscript of an associative array.
  declare -A in_default=()
  while IFS= read -r line; do
    if [[ -n "$line" ]]; then in_default[$line]=1; fi
  done <<< "$default_list"
  # A test is a line '<binary id> <test name>'; the binary id begins with its package's name.
  filter="" count=0
  while read -r binary name; do
    [[ -n "$name" ]] || continue
    package="${binary%%::*}"
    if [[ " ${crypto_packs[*]-} " == *" $package "* ]]; then
      count=$((count + 1))
    elif [[ " ${others[*]-} " == *" $package "* && ! -v "in_default[$binary $name]" ]]; then
      filter+="(binary_id(=$binary) & test(=$name)) | "
      count=$((count + 1))
    fi
  done <<< "$pq_list"
  for arg in ${crypto_packs[@]+"${crypto_packs[@]}"}; do
    [[ "$arg" == -p ]] || filter+="package(=$arg) | "
  done
  filter="${filter% | }"
  echo "check-rust: the post-quantum pass runs $count tests, those the feature changes;" \
    "CI runs every test of both passes."
  if [[ -n "$filter" ]]; then
    env "${unnamed[@]}" cargo nextest run "${pq_packs[@]}" --locked --features "$pq_features" \
      --retries 0 -E "$filter"
  fi
  # The doctests of the whole selection, as each pass runs them (DEV-tests-run-by-nextest §2), on
  # the build the pass made.
  if with_library "${pq_packs[@]}"; then
    env "${unnamed[@]}" cargo test "${pq_packs[@]}" --locked --features "$pq_features" --doc
  fi
elif ((${#pq_packs[@]})); then
  env "${unnamed[@]}" cargo nextest run "${pq_packs[@]}" --locked --features "$pq_features" --retries 0
  if with_library "${pq_packs[@]}"; then
    env "${unnamed[@]}" cargo test "${pq_packs[@]}" --locked --features "$pq_features" --doc
  fi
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
if ((${#pq_sel[@]})); then
  cargo clippy "${pq_sel[@]}" --all-targets --locked --features "$pq_features" -- -D warnings
fi
if in_scope opamp-connect; then
  for feature in "" client server; do
    cargo clippy -p opamp-connect --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope fleet-pki; then
  for feature in "" issue post-quantum issue,post-quantum; do
    cargo clippy -p fleet-pki --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope fleet-tls; then
  for feature in "" client post-quantum client,post-quantum; do
    cargo clippy -p fleet-tls --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope fleet-transport; then
  for feature in "" response client server; do
    cargo clippy -p fleet-transport --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
# The wrapped kinds are the features of fleet-agent's [features] table other than `default` and
# `post-quantum`, read from there so that a kind adds its feature and nothing here.
mapfile -t kinds < <(sed -n '/^\[features\]/,/^\[/{/^[a-z0-9_-]* *=/p;}' crates/fleet-agent/Cargo.toml \
  | cut -d= -f1 | tr -d ' ' | grep -vx -e default -e post-quantum || true)
# Without a kind, the build without any is the default pass's, which lints and tests it already
# (DEV-local-pq-tests-what-differs §6).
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
