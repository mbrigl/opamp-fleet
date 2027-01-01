#!/usr/bin/env bash
#
# Self-test of scripts/check-rust.sh and its changed mode.
# Verifies: DEV-local-gate-scopes-affected-crates
# Verifies: DEV-tests-nextest-sensor-chromium
# Verifies: SEC-post-quantum-hybrid
# Verifies: OPS-each-program-stamps-its-version
#
# Each case runs a copy of the check in a throwaway git repository: a workspace of eleven crates
# named as this repository's, with the manifests, the tests and the fuzz manifest the check reads,
# and a stub `cargo` first on PATH. The stub writes each command it receives to a file and answers
# each 'cargo tree' query of the check by its exact command line, the workspace's graph with a fixed
# resolve of this repository's crates; it refuses any other query, and a case names each one it
# refused. A case changes paths on a branch, runs the check, and asserts the commands the stub
# received and the first line the check printed. Nothing is built. This self-test alone runs the
# check. Cases also hold that nuc.toml declares the check with --changed, that the rust job of
# `ci.yml` runs the check without it, and that the check skips where the checks job sets
# FLEET_GATE_SKIPS_PRODUCT. Others hold the structural tests before the build, the runner of the
# tests: cargo-nextest without a retry, the doctests under 'cargo test --doc', the store and G-20
# variables unset for both and every other variable kept, a missing or failing cargo-nextest failing
# the check, the serial group of .config/nextest.toml, and one cargo-nextest version in the Dev
# Container, the `rust` job and the check's install hint. The last hold that no program's normal
# graph names git2, and that hivevm-release runs with `build` where it is in scope.
#
# The stub cannot show how Cargo takes a feature argument, so the last cases run the check on a
# workspace of path crates under the real cargo, with the toolchain of rust-toolchain.toml: its
# 'cargo tree' queries are Cargo's, and each build, test and lint is resolved by the real
# 'cargo tree' of the same selection and features. Nothing is built there either.
#
# Usage:
#     scripts/test-check-rust.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
# The copies here run outside any run of the gate, so none waits for its builds.
unset NUC_GATE_LOCK_HOLDER

# g <dir> <git args...> — git in the fixture with an identity, so that commits need no config.
g() {
  local dir="$1"; shift
  fixture "$dir"
  git -C "$dir" -c user.name=t -c user.email=t@example.invalid "$@"
}

PQ="fleet-agent/post-quantum,fleet-server/post-quantum,fleet-server-ha/post-quantum,fleet-tools/post-quantum"
GRAPH_QUERY="tree --workspace --locked -e normal,build,dev --target all --all-features --depth 1 --no-dedupe --prefix depth --format {p}"
CLIENT_QUERY="tree -p fleet-agent --locked -e normal --target all --all-features --prefix none --format {p} [{f}]"
OPAMP_QUERY="tree -p hivevm-opamp-connect --locked -e normal --target all --no-default-features --features client,server --prefix none --format {p}"
TRANSPORT_QUERY="tree -p hivevm-transport --locked -e normal,build --target all --prefix none --format {p}"
PROGRAMS_QUERY="tree -p fleet-agent -p fleet-server -p fleet-server-ha -p fleet-tools --locked -e normal --target all --features $PQ --prefix none --format {p}"
DEFAULT_QUERY="tree --workspace --locked -e normal,build --target all --prefix none"
PQ_QUERY="$DEFAULT_QUERY --features $PQ"
# x509_query <version> — the query of the crates that depend on that x509-cert directly.
x509_query() {
  echo "tree --workspace --locked -e normal,build --target all -i x509-cert@$1 --depth 1 --prefix none --format {p}"
}

# The workspace, its members in the order of this repository's manifest. Each crate with the
# post-quantum feature declares it; fleet-agent declares two wrapped kinds besides, hivevm-pki
# `issue`, hivevm-tls `client`, hivevm-transport `response`, `client` and `server`, and
# hivevm-opamp-connect `client` and `server`. hivevm-opamp, fleet-protocol, hivevm-transport and
# hivevm-opamp-connect declare no post-quantum feature (SEC-post-quantum-hybrid §2);
# fleet-agent, fleet-server and fleet-tools declare one that only forwards (§3). fleet-server-ha,
# the fourth program, is in the fixture the real cargo resolves alone.
repo="$work/repo"
mkdir -p "$repo/scripts/lib" "$repo/bin" "$repo/.cargo" "$repo/docs" "$repo/config/examples" "$repo/fuzz"
cp "$ROOT/scripts/check-rust.sh" "$repo/scripts/"
cp "$ROOT/scripts/lib/root.sh" "$repo/scripts/lib/"
cp "$ROOT/scripts/lib/softhsm.sh" "$ROOT/scripts/lib/store-skips.sh" "$ROOT/scripts/lib/git.sh" \
  "$ROOT/scripts/lib/scope.sh" "$ROOT/scripts/lib/build.sh" "$repo/scripts/lib/"
members=(hivevm-pki hivevm-tls hivevm-transport hivevm-opamp hivevm-opamp-connect hivevm-release fleet-protocol hivevm-archive fleet-server fleet-agent fleet-tools)
{
  printf '[workspace]\nmembers = ['
  for m in "${members[@]}"; do printf '"crates/%s"%s' "$m" "$([[ "$m" == fleet-tools ]] || echo ', ')"; done
  printf ']\n'
} > "$repo/Cargo.toml"
for m in "${members[@]}"; do
  mkdir -p "$repo/crates/$m/src" "$repo/crates/$m/tests"
  printf '[package]\nname = "%s"\n' "$m" > "$repo/crates/$m/Cargo.toml"
  case "$m" in
    hivevm-archive) ;;
    hivevm-opamp | fleet-protocol) printf '\n[dependencies]\n' >> "$repo/crates/$m/Cargo.toml" ;;
    hivevm-opamp-connect) printf '\n[features]\nclient = []\nserver = []\n\n[dependencies]\n' \
      >> "$repo/crates/$m/Cargo.toml" ;;
    hivevm-release) printf '\n[features]\nbuild = []\n' >> "$repo/crates/$m/Cargo.toml" ;;
    hivevm-pki) printf '\n[features]\nending = []\nissue = []\npost-quantum = []\npkcs11 = []\npkcs12 = []\n' >> "$repo/crates/$m/Cargo.toml" ;;
    hivevm-tls) printf '\n[features]\nclient = []\npost-quantum = []\n' >> "$repo/crates/$m/Cargo.toml" ;;
    hivevm-transport) printf '\n[features]\nresponse = []\nclient = []\nserver = []\n' \
      >> "$repo/crates/$m/Cargo.toml" ;;
    fleet-agent) printf '\n[features]\ndefault = ["kind-a", "kind-b"]\npost-quantum = []\nkind-a = []\nkind-b = []\n\n[dependencies]\n' \
      >> "$repo/crates/$m/Cargo.toml" ;;
    *) printf '\n[features]\npost-quantum = []\n\n[dependencies]\n' >> "$repo/crates/$m/Cargo.toml" ;;
  esac
  printf '//! %s\n' "$m" > "$repo/crates/$m/src/lib.rs"
done
# fleet-tools compiles in one file of config/examples/, not the other.
printf 'pub const X: &str = include_str!("../../../config/examples/x.yaml");\n' >> "$repo/crates/fleet-tools/src/lib.rs"
: > "$repo/config/examples/x.yaml"
: > "$repo/config/examples/y.yaml"
# A structural test, a test that reads the tree and says why it is not structural, and a plain one.
printf '//! Structural: reads a source.\n' > "$repo/crates/fleet-protocol/tests/marked.rs"
printf '//! Runs a script.\n//!\n//! Not structural: it runs the script.\nconst D: &str = env!("CARGO_MANIFEST_DIR");\n' \
  > "$repo/crates/fleet-tools/tests/reader.rs"
printf '//! A test.\n' > "$repo/crates/fleet-server/tests/plain.rs"
# A second structural test, in a crate the members list before fleet-protocol though its path and
# its name sort after those of fleet-protocol's; one that names the mark below its first line; and a
# test of a fixture it writes, whose comment names the variable without reading it.
printf '//! Structural: reads a manifest.\n' > "$repo/crates/hivevm-pki/tests/pki_manifest.rs"
printf '//! A test.\n//! Structural: no.\n' > "$repo/crates/fleet-protocol/tests/later.rs"
# shellcheck disable=SC2016 # the backticks are the comment's
printf '//! A test of a file it writes; `CARGO_MANIFEST_DIR` is not read here.\n' \
  > "$repo/crates/hivevm-archive/tests/fixture.rs"
printf '[package]\nname = "fuzz"\n\n[dependencies]\n' > "$repo/fuzz/Cargo.toml"
for m in hivevm-opamp fleet-agent fleet-server hivevm-tls hivevm-pki fleet-protocol hivevm-archive; do
  printf '%s = { path = "../crates/%s" }\n' "$m" "$m" >> "$repo/fuzz/Cargo.toml"
done
: > "$repo/Cargo.lock"
: > "$repo/rust-toolchain.toml"
: > "$repo/.cargo/config.toml"
: > "$repo/docs/a.md"
# The resolve of this repository's workspace, as 'cargo tree' prints the graph query: each member
# at depth 0 and its direct dependencies at depth 1, a crate of the registry among them.
{
  echo "0hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)"
  echo "1ring v0.17.14"
  echo "0hivevm-tls v0.1.0 (@ROOT@/crates/hivevm-tls)"
  echo "1hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)"
  echo "0hivevm-transport v0.1.0 (@ROOT@/crates/hivevm-transport)"
  echo "0hivevm-opamp v0.20.0 (@ROOT@/crates/hivevm-opamp)"
  echo "1prost v0.14.1"
  echo "0hivevm-opamp-connect v0.1.0 (@ROOT@/crates/hivevm-opamp-connect)"
  echo "1hivevm-opamp v0.20.0 (@ROOT@/crates/hivevm-opamp)"
  echo "1hivevm-tls v0.1.0 (@ROOT@/crates/hivevm-tls)"
  echo "1hivevm-transport v0.1.0 (@ROOT@/crates/hivevm-transport)"
  echo "0hivevm-release v0.8.11 (@ROOT@/crates/hivevm-release)"
  echo "0fleet-protocol v0.8.11 (@ROOT@/crates/fleet-protocol)"
  echo "1hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)"
  echo "1hivevm-release v0.8.11 (@ROOT@/crates/hivevm-release)"
  echo "0hivevm-archive v0.8.11 (@ROOT@/crates/hivevm-archive)"
  echo "1fleet-protocol v0.8.11 (@ROOT@/crates/fleet-protocol)"
  echo "0fleet-server v0.8.11 (@ROOT@/crates/fleet-server)"
  for d in hivevm-pki hivevm-tls hivevm-transport fleet-protocol hivevm-opamp hivevm-opamp-connect fleet-agent; do echo "1$d v0.8.11 (@ROOT@/crates/$d)"; done
  echo "0fleet-agent v0.8.11 (@ROOT@/crates/fleet-agent)"
  for d in hivevm-pki hivevm-tls hivevm-transport fleet-protocol hivevm-archive hivevm-opamp hivevm-opamp-connect fleet-server; do echo "1$d v0.8.11 (@ROOT@/crates/$d)"; done
  echo "0fleet-tools v0.8.11 (@ROOT@/crates/fleet-tools)"
  for d in hivevm-pki hivevm-tls fleet-protocol hivevm-archive hivevm-opamp hivevm-opamp-connect fleet-agent fleet-server; do echo "1$d v0.8.11 (@ROOT@/crates/$d)"; done
} > "$work/graph"
# The default graph and that with the programs' feature, as the graph check reads them: an older
# x509-cert through another crate, and the version hivevm-pki takes with the feature, here through
# fleet-protocol's p12-keystore alone; with the feature, ml-dsa and libcrux-ml-kem besides.
cat > "$work/graph-default" <<'GRAPH'
hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)
x509-cert v0.2.5
p12-keystore v0.4.1
x509-cert v0.3.1
x509-cert v0.3.1 (*)
GRAPH
cat "$work/graph-default" - > "$work/graph-pq" <<'GRAPH'
ml-dsa v0.1.0
libcrux-ml-kem v0.0.4
GRAPH
# The stub answers each 'cargo tree' query of the check by its exact command line, from the
# queries above, and refuses any other: it names the query in $CARGO_UNANSWERED, which a case at
# the end reads, so a query added to the check without an answer here fails this self-test by
# name rather than reading as an empty graph.
cat > "$repo/bin/cargo" <<'STUB'
#!/bin/sh
echo "$*" >> "$CARGO_CALLS"
# Each test run, with the FLEET_ variables it sees, sorted.
case "$*" in
  "nextest run "* | "test "*" --doc")
    echo "$* |$(env | grep '^FLEET_' | sort | sed 's/^/ /' | tr -d '\n')" >> "$CARGO_ENVS" ;;
esac
if [ "$*" = "$CARGO_FAILS" ]; then echo "error: the stub fails '$*'" >&2; exit 101; fi
case "$*" in
  "nextest --version")
    if [ -n "${CARGO_NEXTEST_MISSING:-}" ]; then echo "error: no such command: nextest" >&2; exit 101; fi ;;
  "nextest run "*)
    if [ -n "${CARGO_NEXTEST_FAIL:-}" ]; then echo "error: test run failed" >&2; exit 100; fi
    # The tests on a store that skip, as they record themselves.
    if [ -n "${CARGO_SKIPS:-}" ]; then printf "$CARGO_SKIPS" >> "$FLEET_TEST_SKIPPED"; fi ;;
  "$CARGO_Q_X509_OLD" | "$CARGO_Q_X509_NEW")
    if [ -n "${CARGO_X509_FAIL:-}" ]; then echo "error: package ID specification" >&2; exit 101; fi
    if [ -n "${CARGO_X509_EMPTY:-}" ]; then exit 0; fi
    if [ "$*" = "$CARGO_Q_X509_OLD" ]; then
      printf 'x509-cert v0.2.5\ntokio-postgres-rustls v0.14.0\n'
    else
      printf 'x509-cert v0.3.1\ncms v0.3.0-rc.2\npkcs12 v0.2.0-rc.0\n'
      if [ -n "${CARGO_X509_DEP:-}" ]; then echo "$CARGO_X509_DEP"; fi
    fi ;;
  "$CARGO_Q_GRAPH") sed "s|@ROOT@|$PWD|g" "$CARGO_GRAPH" ;;
  "$CARGO_Q_PQ") sed "s|@ROOT@|/x|g" "$CARGO_GRAPH_PQ" ;;
  "$CARGO_Q_DEFAULT") sed "s|@ROOT@|/x|g" "$CARGO_GRAPH_DEFAULT" ;;
  "$CARGO_Q_CLIENT")
    if [ -n "${CARGO_CLIENT_FAIL:-}" ]; then echo "error: package ID specification" >&2; exit 101; fi
    if [ -n "${CARGO_CLIENT_EMPTY:-}" ]; then exit 0; fi
    echo "fleet-agent v0.8.11 (/x/crates/fleet-agent) [default]"
    if [ -n "$CARGO_CLIENT_HTTP" ]; then echo "$CARGO_CLIENT_HTTP"; fi
    if [ -n "${CARGO_CLIENT_PKI:-}" ]; then echo "$CARGO_CLIENT_PKI"; fi ;;
  "$CARGO_Q_OPAMP")
    if [ -n "${CARGO_OPAMP_FAIL:-}" ]; then echo "error: package ID specification" >&2; exit 101; fi
    if [ -n "${CARGO_OPAMP_EMPTY:-}" ]; then exit 0; fi
    printf 'hivevm-opamp-connect v0.1.0 (/x/crates/hivevm-opamp-connect)\nhivevm-opamp v0.20.0 (/x/crates/hivevm-opamp)\nhivevm-tls v0.1.0 (/x/crates/hivevm-tls)\n'
    if [ -n "${CARGO_OPAMP_PKI:-}" ]; then echo "$CARGO_OPAMP_PKI"; fi ;;
  "$CARGO_Q_TRANSPORT")
    if [ -n "${CARGO_TRANSPORT_FAIL:-}" ]; then echo "error: package ID specification" >&2; exit 101; fi
    if [ -n "${CARGO_TRANSPORT_EMPTY:-}" ]; then exit 0; fi
    echo "hivevm-transport v0.1.0 (/x/crates/hivevm-transport)"
    if [ -n "${CARGO_TRANSPORT_DEP:-}" ]; then echo "$CARGO_TRANSPORT_DEP"; fi ;;
  "$CARGO_Q_PROGRAMS")
    if [ -n "${CARGO_PROGRAMS_FAIL:-}" ]; then echo "error: package ID specification" >&2; exit 101; fi
    if [ -n "${CARGO_PROGRAMS_EMPTY:-}" ]; then exit 0; fi
    for p in fleet-agent fleet-server fleet-server-ha fleet-tools; do echo "$p v0.8.11 (/x/crates/$p)"; done
    if [ -n "${CARGO_PROGRAMS_DEP:-}" ]; then echo "$CARGO_PROGRAMS_DEP"; fi ;;
  "tree "*)
    echo "$*" >> "$CARGO_UNANSWERED"
    echo "stub cargo: no answer to 'cargo $*'" >&2
    exit 101 ;;
esac
exit 0
STUB
chmod +x "$repo/bin/cargo"
git -C "$repo" init -q -b main
g "$repo" add -A
g "$repo" commit -q -m init
calls="$work/calls"
envs="$work/envs"

# The commands of the run of the whole workspace, in their order, as the stub receives them.
whole=(
  "nextest --version"
  "test --workspace --locked --test pki_manifest"
  "test --workspace --locked --test marked"
  "build --workspace --locked"
  "$DEFAULT_QUERY"
  "$PQ_QUERY"
  "$(x509_query 0.2.5)"
  "$(x509_query 0.3.1)"
  "$CLIENT_QUERY"
  "$OPAMP_QUERY"
  "$TRANSPORT_QUERY"
  "$PROGRAMS_QUERY"
  "nextest run --workspace --locked --retries 0"
  "test --workspace --locked --doc"
  "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0"
  "test -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --doc"
  "nextest run -p hivevm-tls --locked --no-default-features --features client --retries 0"
  "test -p hivevm-tls --locked --no-default-features --features client --doc"
  "nextest run -p hivevm-release --locked --features build --retries 0"
  "test -p hivevm-release --locked --features build --doc"
  "test -p fleet-server --test pkcs11 --locked -- --nocapture"
  "test -p fleet-tools --locked -- --nocapture token"
  "fmt --all --check"
  "clippy --workspace --all-targets --locked -- -D warnings"
)
for f in "" client server; do
  whole+=("clippy -p hivevm-opamp-connect --all-targets --locked --no-default-features --features $f -- -D warnings")
done
for f in "" ending issue post-quantum issue,post-quantum pkcs11 pkcs12; do
  whole+=("clippy -p hivevm-pki --all-targets --locked --no-default-features --features $f -- -D warnings")
done
for f in "" client post-quantum client,post-quantum; do
  whole+=("clippy -p hivevm-tls --all-targets --locked --no-default-features --features $f -- -D warnings")
done
whole+=("clippy -p hivevm-release --all-targets --locked --features build -- -D warnings")
for f in "" pack; do
  whole+=("clippy -p hivevm-archive --all-targets --locked --no-default-features --features $f -- -D warnings")
done
for f in "" response client server; do
  whole+=("clippy -p hivevm-transport --all-targets --locked --no-default-features --features $f -- -D warnings")
done
for f in "" kind-a kind-b; do
  whole+=("clippy -p fleet-agent --all-targets --locked --no-default-features --features $f -- -D warnings")
done
whole+=(
  "test -p fleet-agent --locked --no-default-features"
  "check --manifest-path fuzz/Cargo.toml --locked --target-dir target"
)

# branch <path>... — the branch 'feature' from main, with each path changed, a new one untracked:
# a comment line added, so a changed script still runs.
branch() {
  local p
  g "$repo" switch -q -f -C feature main
  git -C "$repo" clean -q -fd -e bin
  for p in "$@"; do
    mkdir -p "$repo/$(dirname "$p")"
    echo '# changed' >> "$repo/$p"
  done
}

# rust [args...] — run the copy in the fixture, the stub answering the graph query from $GRAPH, else
# from the resolve above; the query of the Client's graph with fleet-agent, $CLIENT_HTTP, which is
# reqwest with its default features where it is unset, and $CLIENT_PKI, with nothing when
# $CLIENT_EMPTY is set, or failing it when $CLIENT_FAIL is set; and the query of
# hivevm-opamp-connect's graph with hivevm-opamp-connect, hivevm-opamp, hivevm-tls and $OPAMP_PKI,
# with nothing when $OPAMP_EMPTY is set, or failing it when $OPAMP_FAIL is set; and the query of
# hivevm-transport's graph with hivevm-transport and $TRANSPORT_DEP, with nothing when
# $TRANSPORT_EMPTY is set, or failing it when $TRANSPORT_FAIL is set; and the query of the
# programs' graph with the four programs and $PROGRAMS_DEP, with nothing when $PROGRAMS_EMPTY is
# set, or failing it when $PROGRAMS_FAIL is set; and 'cargo nextest' missing
# when $NEXTEST_MISSING is set, or its run failing when $NEXTEST_FAIL is set; and the command $FAILS
# failing. The store and G-20 variables are set, as a developer's may be, one of each store added
# later among them, and another FLEET_ variable. Sets OUT to its output, RC to its exit code, CALLS
# to the commands the stub received, one per line, and ENVS to the test runs, each with the FLEET_
# variables it saw.
rust() {
  : > "$calls"
  : > "$envs"
  OUT="$(cd "$repo" && env -i PATH="$repo/bin:$PATH" HOME="$work" CARGO_CALLS="$calls" \
    CARGO_ENVS="$envs" CARGO_NEXTEST_MISSING="${NEXTEST_MISSING:-}" \
    CARGO_NEXTEST_FAIL="${NEXTEST_FAIL:-}" CARGO_SKIPS="${SKIPS:-}" FLEET_TEST_POSTGRES_URL=pg \
    FLEET_TEST_POSTGRES_ADDED_LATER=x FLEET_TEST_S3_ENDPOINT=s3 FLEET_TEST_S3_ADDED_LATER=x \
    FLEET_G20_STACK=g20 FLEET_TEST_OTHER=1 CARGO_FAILS="${FAILS:-}" \
    CARGO_UNANSWERED="$work/unanswered" CARGO_Q_GRAPH="$GRAPH_QUERY" CARGO_Q_DEFAULT="$DEFAULT_QUERY" \
    CARGO_Q_PQ="$PQ_QUERY" CARGO_Q_CLIENT="$CLIENT_QUERY" CARGO_Q_OPAMP="$OPAMP_QUERY" \
    CARGO_Q_TRANSPORT="$TRANSPORT_QUERY" CARGO_Q_X509_OLD="$(x509_query 0.2.5)" \
    CARGO_Q_X509_NEW="$(x509_query 0.3.1)" CARGO_CLIENT_HTTP="${CLIENT_HTTP-reqwest v0.13.5 [default]}" \
    CARGO_GRAPH="${GRAPH:-$work/graph}" CARGO_GRAPH_DEFAULT="${GRAPH_DEFAULT:-$work/graph-default}" \
    CARGO_GRAPH_PQ="${GRAPH_PQ:-$work/graph-pq}" CARGO_X509_DEP="${X509_DEP:-}" \
    CARGO_X509_FAIL="${X509_FAIL:-}" CARGO_X509_EMPTY="${X509_EMPTY:-}" CARGO_CLIENT_PKI="${CLIENT_PKI:-}" \
    CARGO_CLIENT_FAIL="${CLIENT_FAIL:-}" CARGO_OPAMP_PKI="${OPAMP_PKI:-}" \
    CARGO_OPAMP_FAIL="${OPAMP_FAIL:-}" CARGO_CLIENT_EMPTY="${CLIENT_EMPTY:-}" \
    CARGO_OPAMP_EMPTY="${OPAMP_EMPTY:-}" CARGO_TRANSPORT_DEP="${TRANSPORT_DEP:-}" \
    CARGO_TRANSPORT_FAIL="${TRANSPORT_FAIL:-}" CARGO_TRANSPORT_EMPTY="${TRANSPORT_EMPTY:-}" \
    CARGO_Q_PROGRAMS="$PROGRAMS_QUERY" CARGO_PROGRAMS_DEP="${PROGRAMS_DEP:-}" \
    CARGO_PROGRAMS_FAIL="${PROGRAMS_FAIL:-}" CARGO_PROGRAMS_EMPTY="${PROGRAMS_EMPTY:-}" \
    FLEET_TEST_PKCS11_MODULE=stub bash scripts/check-rust.sh "$@" 2>&1)"
  RC=$?
  CALLS="$(cat "$calls")"
  ENVS="$(cat "$envs")"
}

# ran <case> <command> — the stub received the command; not_ran — it did not.
ran() { check "$1: runs '$2'" grep -qxF -- "$2" <<< "$CALLS"; }
not_ran() { check "$1: does not run '$2'" test "$(grep -cxF -- "$2" <<< "$CALLS")" -eq 0; }

# The commands of the default pass that name crates: build, tests, doctests and lint.
DEFAULT_PASS='^build (-p [a-z-]+ )+--locked$|^nextest run (-p [a-z-]+ )+--locked --retries 0$|^test (-p [a-z-]+ )+--locked --doc$|^clippy (-p [a-z-]+ )+--all-targets --locked -- -D warnings$'

# packs <crate>... — the crates as the -p arguments of one command.
packs() { local c out=""; for c in "$@"; do out+="-p $c "; done; echo "${out% }"; }

# --- the whole workspace ---------------------------------------------------------------------

expected="$(printf '%s\n' "${whole[@]}")"
# A whole run with --changed runs the same commands: one pass, no tests chosen for a second
# (SEC-post-quantum-hybrid §6).
expected_changed="$expected"
branch crates/fleet-tools/src/lib.rs
rust
check "without --changed, the check passes" test "$RC" -eq 0
check "without --changed, the stub receives exactly the commands of the whole run" test "$CALLS" = "$expected"
[[ "$CALLS" == "$expected" ]] || diff <(echo "$expected") <(echo "$CALLS") | sed 's/^/    /' >&2
# The structural tests run before the workspace's build, in the order of the members, not of
# their paths, and with the workspace's features; one not marked on its first line does not run
# there.
check "the structural tests run first, by member, then the workspace's build" \
  test "$(sed -n '2,4p' <<< "$CALLS" | tr '\n' ';')" = \
  "test --workspace --locked --test pki_manifest;test --workspace --locked --test marked;build --workspace --locked;"
not_ran "a test that names the mark below its first line" "test --workspace --locked --test later"

for path in Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml scripts/check-rust.sh \
  scripts/lib/root.sh scripts/lib/softhsm.sh scripts/lib/store-skips.sh scripts/lib/git.sh \
  scripts/lib/scope.sh scripts/lib/build.sh; do
  branch crates/fleet-tools/src/lib.rs "$path"
  rust --changed
  check "a change to $path: the check passes" test "$RC" -eq 0
  check "a change to $path runs the whole workspace" test "$CALLS" = "$expected_changed"
  check "a change to $path: the first line says why the run is whole" \
    test "$(head -n 1 <<< "$OUT")" = "check-rust: the whole workspace, as $path changed."
done

g "$repo" switch -q -f main
echo changed >> "$repo/crates/fleet-tools/src/lib.rs"
rust --changed
check "on main, the run is whole" test "$CALLS" = "$expected_changed"
check "on main, the first line says so" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: the whole workspace, as the checkout is on main."
git -C "$repo" checkout -q -- .

# Without a merge base: the branch has no main to compare with.
g "$repo" switch -q -f -C feature main
g "$repo" branch -q -m main trunk
rust --changed
check "without a merge base, the run is whole" test "$CALLS" = "$expected_changed"
check "without a merge base, the first line says so" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: the whole workspace, as no merge base with origin/main or main."
g "$repo" branch -q -m trunk main

# --- the affected crates ---------------------------------------------------------------------

# The affected crates for a change in each crate, those that depend on it included, in the order
# of the members: the table of DEV-local-gate-scopes-affected-crates.
while IFS='|' read -r crate affected; do
  # shellcheck disable=SC2086 # one crate per word
  set -- $affected
  branch "crates/$crate/src/lib.rs"
  rust --changed
  name="a change to $crate"
  check "$name: the check passes" test "$RC" -eq 0
  check "$name: the first line names the affected crates" \
    test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: $*; CI runs the whole workspace."
  ran "$name" "build $(packs "$@") --locked"
  ran "$name" "nextest run $(packs "$@") --locked --retries 0"
  ran "$name" "test $(packs "$@") --locked --doc"
  ran "$name" "clippy $(packs "$@") --all-targets --locked -- -D warnings"
  not_ran "$name" "build --workspace --locked"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
done <<'TABLE'
hivevm-pki|hivevm-pki hivevm-tls hivevm-opamp-connect fleet-protocol hivevm-archive fleet-server fleet-agent fleet-tools
hivevm-tls|hivevm-tls hivevm-opamp-connect fleet-server fleet-agent fleet-tools
hivevm-transport|hivevm-transport hivevm-opamp-connect fleet-server fleet-agent fleet-tools
hivevm-opamp|hivevm-opamp hivevm-opamp-connect fleet-server fleet-agent fleet-tools
hivevm-opamp-connect|hivevm-opamp-connect fleet-server fleet-agent fleet-tools
hivevm-release|hivevm-release fleet-protocol hivevm-archive fleet-server fleet-agent fleet-tools
fleet-protocol|fleet-protocol hivevm-archive fleet-server fleet-agent fleet-tools
hivevm-archive|hivevm-archive fleet-server fleet-agent fleet-tools
fleet-server|fleet-server fleet-agent fleet-tools
fleet-agent|fleet-server fleet-agent fleet-tools
fleet-tools|fleet-tools
TABLE

# A change that affects every crate runs the whole workspace, and says so: every crate but
# hivevm-transport, hivevm-opamp and hivevm-release depends on hivevm-pki, through hivevm-tls or
# fleet-protocol.
branch crates/hivevm-pki/src/lib.rs crates/hivevm-transport/src/lib.rs crates/hivevm-opamp/src/lib.rs \
  crates/hivevm-release/src/lib.rs
rust --changed
check "a change that affects every crate runs the whole workspace" test "$(grep -vxF "$GRAPH_QUERY" <<< "$CALLS")" = "$expected_changed"
check "a change that affects every crate: the first line says so" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: the whole workspace, as every crate is affected."

# A crate is changed by a file outside its directory that it compiles in, and by an untracked file.
branch config/examples/x.yaml
rust --changed
check "a file fleet-tools compiles in changes fleet-tools" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: fleet-tools; CI runs the whole workspace."
branch crates/fleet-tools/src/new.rs
rust --changed
check "an untracked file of fleet-tools changes fleet-tools" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: fleet-tools; CI runs the whole workspace."

# No affected crate: a change to a document, or to a file of config/examples/ no crate compiles in.
for path in docs/a.md config/examples/y.yaml; do
  branch "$path"
  rust --changed
  name="a change to $path alone"
  check "$name: the check passes" test "$RC" -eq 0
  check "$name: the first line names no affected crate" \
    test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: none; CI runs the whole workspace."
  ran "$name" "$GRAPH_QUERY"
  ran "$name" "test --workspace --locked --test marked"
  ran "$name" "test --workspace --locked --test reader"
  # A test of a fixture it writes, whose comment names the variable unquoted, reads no tree.
  not_ran "$name" "test --workspace --locked --test fixture"
  ran "$name" "$DEFAULT_QUERY"
  ran "$name" "$PQ_QUERY"
  ran "$name" "fmt --all --check"
  not_ran "$name" "build --workspace --locked"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
  not_ran "$name" "test --workspace --locked --doc"
  not_ran "$name" "clippy --workspace --all-targets --locked -- -D warnings"
  check "$name: no build, test or lint of the default pass names a crate" \
    test "$(grep -cE "$DEFAULT_PASS" <<< "$CALLS")" -eq 0
done

# A test that reads the tree without a mark or a reason ends a scoped run as it ends a whole one.
branch docs/a.md
mkdir -p "$repo/crates/hivevm-archive/tests"
printf '//! Reads.\nconst D: &str = env!("CARGO_MANIFEST_DIR");\n' > "$repo/crates/hivevm-archive/tests/unmarked.rs"
rust --changed
check "an unmarked test that reads the tree fails a scoped run" test "$RC" -ne 0
check "an unmarked test that reads the tree is named" grep -qF "crates/hivevm-archive/tests/unmarked.rs" <<< "$OUT"
rm "$repo/crates/hivevm-archive/tests/unmarked.rs"

# The first structural test that fails ends the run: a change they refuse fails without the build.
branch crates/fleet-tools/src/lib.rs
FAILS="test --workspace --locked --test pki_manifest" rust
check "a structural test that fails ends the check" test "$RC" -ne 0
check "a structural test that fails ends the run before the workspace's build" \
  test "$(tail -n 1 <<< "$CALLS")" = "test --workspace --locked --test pki_manifest"
# A test that reads the tree through "CARGO_MANIFEST_DIR" without the mark, or left out without a
# reason, ends the whole run before any cargo run but the query for cargo-nextest.
reads='fn source() -> String {\n    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));\n'
reads+='    std::fs::read_to_string(p.join("src/lib.rs")).unwrap()\n}\n'
for header in '//! Reads the source.\n' '//! Reads the source.\n//!\n//! Not structural:\n'; do
  branch crates/fleet-tools/src/lib.rs
  # shellcheck disable=SC2059 # the header and the body are formats of their own
  printf "$header$reads" > "$repo/crates/hivevm-archive/tests/reads_source.rs"
  rust
  name="a test that reads the tree without the mark"
  [[ "$header" == *Not* ]] && name="a test that reads the tree, left out without a reason,"
  check "$name fails the whole run" test "$RC" -ne 0
  check "$name is named" grep -qF "crates/hivevm-archive/tests/reads_source.rs" <<< "$OUT"
  check "$name ends the run before any cargo run" test "$CALLS" = "nextest --version"
done

# --- one pass, the plain build of the programs, the matrices, the token tests and the fuzz check

# second_pass — how many builds, checks, tests and lints of the run turn the feature on, by name
# or with --all-features: a second pass of the workspace or of crates with it. Only the lints of
# hivevm-pki and hivevm-tls per feature name it, each of that crate alone without its default
# features (SEC-post-quantum-hybrid §6).
second_pass() {
  grep -E '^(build|check|nextest (run|list)|test|clippy) .*(--features [^ ]*post-quantum|--all-features)' <<< "$CALLS" \
    | grep -cvE -- '^clippy -p hivevm-(pki|tls) --all-targets --locked --no-default-features '
}
branch crates/fleet-tools/src/lib.rs
rust
name="the whole run"
check "$name: no second pass with the feature" test "$(second_pass)" -eq 0
ran "$name" "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0"
ran "$name" "nextest run -p hivevm-tls --locked --no-default-features --features client --retries 0"
# The programs' default build is the plain build of the selection, which takes no development
# dependency (SEC-post-quantum-hybrid §6): no check of the programs of their own.
ran "$name" "build --workspace --locked"
check "$name: no check of the programs" test "$(grep -c '^check -p ' <<< "$CALLS")" -eq 0
# In a scope, the same: one pass, and each affected program in the plain build.
while IFS='|' read -r crate programs; do
  branch "crates/$crate/src/lib.rs"
  rust --changed
  name="a change to $crate"
  check "$name: the check passes" test "$RC" -eq 0
  check "$name: no second pass with the feature" test "$(second_pass)" -eq 0
  build="$(grep -m1 '^build ' <<< "$CALLS" || true)"
  for program in $programs; do
    check "$name: the plain build compiles $program" grep -qE -- "(^| )-p $program( |$)" <<< "$build"
  done
  dev_flags="$(grep -cE -- '--(all-targets|tests|benches|examples)( |$)' <<< "$build" || true)"
  check "$name: the plain build takes no development dependency" test "$dev_flags" -eq 0
  check "$name: no check of the programs" test "$(grep -c '^check -p ' <<< "$CALLS")" -eq 0
done <<'TABLE'
hivevm-pki|fleet-agent fleet-server fleet-tools
hivevm-tls|fleet-agent fleet-server fleet-tools
hivevm-archive|fleet-agent fleet-server fleet-tools
fleet-server|fleet-agent fleet-server fleet-tools
fleet-tools|fleet-tools
TABLE
branch docs/a.md
rust --changed
check "a change to a document alone: no build of a program" \
  test "$(grep -c '^build ' <<< "$CALLS")" -eq 0

# A test that reads the tree runs on its own only where its crate is not affected: the default
# pass runs it where it is. Every crate's change affects fleet-tools in this repository's graph,
# so a resolve in which fleet-tools depends on nothing shows a scope that leaves it out.
branch crates/fleet-tools/src/lib.rs
rust --changed
not_ran "a change to fleet-tools" "test --workspace --locked --test reader"
ran "a change to fleet-tools" "nextest run -p fleet-tools --locked --retries 0"
branch crates/hivevm-opamp/src/lib.rs
rust --changed
check "a change to hivevm-opamp: the reader of fleet-tools runs in the default pass, not on its own" \
  test "$(grep -cxF "test --workspace --locked --test reader" <<< "$CALLS")" -eq 0
sed '/^0fleet-tools /q' "$work/graph" > "$work/graph-no-tools"
branch crates/hivevm-archive/src/lib.rs
GRAPH="$work/graph-no-tools" rust --changed
check "a change to hivevm-archive over that resolve leaves fleet-tools out" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: hivevm-archive fleet-server fleet-agent; CI runs the whole workspace."
ran "a change to hivevm-archive over a graph without fleet-tools' dependency on it" \
  "test --workspace --locked --test reader"

# fleet-tools alone: its token test, and neither the hivevm-opamp-connect lints, the kind lints, the
# token test of fleet-server nor the fuzz check.
branch crates/fleet-tools/src/lib.rs
rust --changed
name="a change to fleet-tools"
ran "$name" "test -p fleet-tools --locked -- --nocapture token"
not_ran "$name" "test -p fleet-server --test pkcs11 --locked -- --nocapture"
not_ran "$name" "check --manifest-path fuzz/Cargo.toml --locked --target-dir target"
not_ran "$name" "test -p fleet-agent --locked --no-default-features"
check "$name: no hivevm-opamp-connect feature lint" test "$(grep -c '^clippy -p hivevm-opamp-connect --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 0
check "$name: no fleet-agent kind lint" test "$(grep -c '^clippy -p fleet-agent .*--no-default-features' <<< "$CALLS")" -eq 0
# A change under fuzz/ alone checks the fuzz targets, and nothing of the default pass.
branch fuzz/fuzz_targets/a.rs
rust --changed
name="a change under fuzz/ alone"
check "$name: the first line names no affected crate" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: none; CI runs the whole workspace."
ran "$name" "check --manifest-path fuzz/Cargo.toml --locked --target-dir target"

# hivevm-opamp: no lint of a feature, which it has none of, the three of hivevm-opamp-connect, which
# depends on it, and the fuzz check, as fuzz/ depends on it.
branch crates/hivevm-opamp/src/lib.rs
rust --changed
name="a change to hivevm-opamp"
check "$name: no hivevm-opamp feature lint" test "$(grep -c '^clippy -p hivevm-opamp --all-targets' <<< "$CALLS")" -eq 0
check "$name: the three hivevm-opamp-connect feature lints" test "$(grep -c '^clippy -p hivevm-opamp-connect --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 3
ran "$name" "check --manifest-path fuzz/Cargo.toml --locked --target-dir target"
# hivevm-opamp-connect: its three feature lints, none with post-quantum, and no lint of
# hivevm-opamp, which it does not affect.
branch crates/hivevm-opamp-connect/src/lib.rs
rust --changed
name="a change to hivevm-opamp-connect"
check "$name: the three hivevm-opamp-connect feature lints" test "$(grep -c '^clippy -p hivevm-opamp-connect --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 3
for f in "" client server; do
  ran "$name" "clippy -p hivevm-opamp-connect --all-targets --locked --no-default-features --features $f -- -D warnings"
done
check "$name: no hivevm-opamp-connect lint names post-quantum" \
  test "$(grep -E '^clippy -p hivevm-opamp-connect ' <<< "$CALLS" | grep -c 'post-quantum')" -eq 0
check "$name: the first line leaves hivevm-opamp out" \
  test "$(head -n 1 <<< "$OUT")" = "check-rust: affected crates: hivevm-opamp-connect fleet-server fleet-agent fleet-tools; CI runs the whole workspace."

# fleet-agent: its lints without and with each kind, its test without kinds, both token tests.
branch crates/fleet-agent/src/lib.rs
rust --changed
name="a change to fleet-agent"
for f in "" kind-a kind-b; do
  ran "$name" "clippy -p fleet-agent --all-targets --locked --no-default-features --features $f -- -D warnings"
done
ran "$name" "test -p fleet-agent --locked --no-default-features"
ran "$name" "test -p fleet-server --test pkcs11 --locked -- --nocapture"
ran "$name" "test -p fleet-tools --locked -- --nocapture token"

# no_kinds — fleet-agent's manifest in the fixture without a wrapped kind, as on main.
no_kinds() {
  local manifest="$repo/crates/fleet-agent/Cargo.toml"
  sed 's/^default = .*/default = []/; /^kind-[ab] = /d' "$manifest" > "$manifest.tmp" \
    && cat "$manifest.tmp" > "$manifest" && rm "$manifest.tmp"
}

# Without a wrapped kind, fleet-agent's build without any is the default pass's: neither the lint
# without a kind nor the test without one runs, and no kind lint.
branch crates/fleet-agent/src/lib.rs
no_kinds
rust --changed
name="a change to fleet-agent without a kind"
check "$name: the check passes" test "$RC" -eq 0
not_ran "$name" "test -p fleet-agent --locked --no-default-features"
check "$name: no lint of fleet-agent alone" \
  test "$(grep -c '^clippy -p fleet-agent ' <<< "$CALLS")" -eq 0
ran "$name" "nextest run -p fleet-server -p fleet-agent -p fleet-tools --locked --retries 0"
branch crates/fleet-tools/src/lib.rs
no_kinds
rust
name="the whole run without a kind"
check "$name: the check passes" test "$RC" -eq 0
not_ran "$name" "test -p fleet-agent --locked --no-default-features"
not_ran "$name" "clippy -p fleet-agent --all-targets --locked --no-default-features --features  -- -D warnings"
git -C "$repo" checkout -q -- crates/fleet-agent/Cargo.toml

# fleet-protocol, hivevm-opamp, hivevm-transport and hivevm-opamp-connect have no post-quantum
# feature (SEC-post-quantum-hybrid §2): a change to one names it nowhere.
for crate in fleet-protocol hivevm-opamp hivevm-transport hivevm-opamp-connect; do
  branch "crates/$crate/src/lib.rs"
  rust --changed
  name="a change to $crate"
  check "$name: no second pass with the feature" test "$(second_pass)" -eq 0
  check "$name: the feature of $crate is named nowhere" \
    test "$(grep -c "$crate/post-quantum" <<< "$CALLS")" -eq 0
done
not_ran "a change to fleet-protocol" "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0"

# A document alone: none of them.
branch docs/a.md
rust --changed
name="a change to a document alone"
check "$name: no second pass with the feature" test "$(second_pass)" -eq 0
check "$name: no token test" test "$(grep -c -- '--nocapture' <<< "$CALLS")" -eq 0
check "$name: no feature or kind lint" test "$(grep -c '^clippy' <<< "$CALLS")" -eq 0
not_ran "$name" "test -p fleet-agent --locked --no-default-features"
not_ran "$name" "check --manifest-path fuzz/Cargo.toml --locked --target-dir target"

# hivevm-pki: its four feature lints; a change to fleet-tools alone runs none of them.
branch crates/hivevm-pki/src/lib.rs
rust --changed
name="a change to hivevm-pki"
for f in "" ending issue post-quantum issue,post-quantum pkcs11 pkcs12; do
  ran "$name" "clippy -p hivevm-pki --all-targets --locked --no-default-features --features $f -- -D warnings"
done
# Its tests and doctests without the feature, which every test build of the workspace turns on
# (SEC-post-quantum-hybrid §6); a change to fleet-tools alone runs neither.
ran "$name" "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0"
ran "$name" "test -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --doc"
branch crates/fleet-tools/src/lib.rs
rust --changed
not_ran "a change to fleet-tools" "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0"
not_ran "a change to fleet-tools" "test -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --doc"
not_ran "a change to fleet-tools" "nextest run -p hivevm-tls --locked --no-default-features --features client --retries 0"
not_ran "a change to fleet-tools" "test -p hivevm-tls --locked --no-default-features --features client --doc"
check "a change to fleet-tools: no hivevm-pki feature lint" \
  test "$(grep -c '^clippy -p hivevm-pki --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 0
check "a change to fleet-tools: no hivevm-tls feature lint" \
  test "$(grep -c '^clippy -p hivevm-tls --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 0
check "a change to fleet-tools: no hivevm-transport feature lint" \
  test "$(grep -c '^clippy -p hivevm-transport --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 0

# hivevm-tls: its four feature lints, and the fuzz check, as fuzz/ depends on it.
branch crates/hivevm-tls/src/lib.rs
rust --changed
name="a change to hivevm-tls"
for f in "" client post-quantum client,post-quantum; do
  ran "$name" "clippy -p hivevm-tls --all-targets --locked --no-default-features --features $f -- -D warnings"
done
# Its tests and doctests without the feature, with `client`, which every test build of the
# workspace turns on (SEC-post-quantum-hybrid §6); hivevm-pki's run is not its own.
ran "$name" "nextest run -p hivevm-tls --locked --no-default-features --features client --retries 0"
ran "$name" "test -p hivevm-tls --locked --no-default-features --features client --doc"
not_ran "$name" "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0"
check "$name: no hivevm-pki feature lint" \
  test "$(grep -c '^clippy -p hivevm-pki --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 0
ran "$name" "check --manifest-path fuzz/Cargo.toml --locked --target-dir target"

# --- the graphs of the post-quantum feature -----------------------------------------------------

# The default graph names neither ml-dsa nor libcrux-ml-kem, and the graph with the programs'
# feature names both; the check reads both in every scope.
branch docs/a.md
rust --changed
ran "a change to a document alone" "$(x509_query 0.3.1)"
for crate in ml-dsa libcrux-ml-kem; do
  { cat "$work/graph-default"; grep "^$crate " "$work/graph-pq"; } > "$work/graph-default-$crate"
  branch crates/fleet-tools/src/lib.rs
  GRAPH_DEFAULT="$work/graph-default-$crate" rust
  name="the default graph names $crate"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says the default build links it" \
    grep -qF "the default build links $crate: it is only for the post-quantum feature" <<< "$OUT"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
  grep -v "^$crate " "$work/graph-pq" > "$work/graph-pq-$crate"
  branch crates/fleet-tools/src/lib.rs
  GRAPH_PQ="$work/graph-pq-$crate" rust
  name="the graph with the feature names no $crate"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says the build with the feature does not link it" \
    grep -qF "the build with the post-quantum feature does not link $crate" <<< "$OUT"
done

# hivevm-pki has no edge to x509-cert in the default graph (SEC-post-quantum-hybrid §1): the
# crates that depend on each x509-cert of that graph directly are read, and the version hivevm-pki
# takes with the feature, reached through p12-keystore alone, passes.
branch crates/fleet-tools/src/lib.rs
X509_DEP="hivevm-pki v0.1.0 (/x/crates/hivevm-pki)" rust
name="the default graph has hivevm-pki depend on x509-cert"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says hivevm-pki links x509-cert" \
  grep -qF "the default build links x509-cert through hivevm-pki" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"
# A crate whose name only begins with hivevm-pki is not it, and hivevm-pki elsewhere in the default
# graph is no edge to x509-cert.
branch crates/fleet-tools/src/lib.rs
X509_DEP="hivevm-pki-extra v0.1.0" rust
check "x509-cert's dependents without hivevm-pki: the check passes" test "$RC" -eq 0
# A 'cargo tree' that fails, or prints no tree of its root, must not read as no hivevm-pki.
branch crates/fleet-tools/src/lib.rs
X509_FAIL=1 rust
name="the query of x509-cert's dependents fails"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says the query failed" grep -qF "'cargo tree -i x509-cert@0.2.5' failed" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"
branch crates/fleet-tools/src/lib.rs
X509_EMPTY=1 rust
name="the query of x509-cert's dependents prints nothing"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says no tree names x509-cert" grep -qF "printed no tree of x509-cert" <<< "$OUT"
# A default graph without x509-cert has no inverted tree to read.
grep -v '^x509-cert ' "$work/graph-default" > "$work/graph-default-no-x509"
branch crates/fleet-tools/src/lib.rs
GRAPH_DEFAULT="$work/graph-default-no-x509" rust
check "a default graph without x509-cert: the check passes" test "$RC" -eq 0
check "a default graph without x509-cert: no inverted tree is read" \
  test "$(grep -c -- ' -i x509-cert@' <<< "$CALLS")" -eq 0

# --- the Client's link to issuing code --------------------------------------------------------

# The normal graph of fleet-agent alone is read in every scope, and fails the run when it turns on
# `issue` of hivevm-pki, whichever other features it turns on beside it.
branch docs/a.md
rust --changed
ran "a change to a document alone" "$CLIENT_QUERY"
for features in "issue" "post-quantum,issue" "issue,post-quantum"; do
  branch crates/fleet-tools/src/lib.rs
  CLIENT_PKI="hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [$features]" rust
  name="the Client's graph turns on hivevm-pki's [$features]"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says the Client links issuing code" grep -qF "the Client links issuing code" <<< "$OUT"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
done
for features in "" "post-quantum" "issued-elsewhere"; do
  branch crates/fleet-tools/src/lib.rs
  CLIENT_PKI="hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [$features]
hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [$features] (*)" rust
  check "the Client's graph with hivevm-pki's [$features]: the check passes" test "$RC" -eq 0
done
# The same graph fails the run when it turns on `pack` of hivevm-archive, which only the operator
# tool may; the unpackers alone pass.
for features in "pack" "default,pack"; do
  branch crates/fleet-tools/src/lib.rs
  CLIENT_PKI="hivevm-archive v0.1.0 (/x/crates/hivevm-archive) [$features]" rust
  name="the Client's graph turns on hivevm-archive's [$features]"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says the Client links a packer" grep -qF "the Client links a packer" <<< "$OUT"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
done
for features in "" "default" "packed"; do
  branch crates/fleet-tools/src/lib.rs
  CLIENT_PKI="hivevm-archive v0.1.0 (/x/crates/hivevm-archive) [$features]" rust
  check "the Client's graph with hivevm-archive's [$features]: the check passes" test "$RC" -eq 0
done
# The same graph fails the run when it turns on `pkcs11` of hivevm-pki or names cryptoki, which
# only the Server and the operator tool may; a feature or package whose name only begins as one of
# them is another.
while IFS= read -r graph; do
  branch crates/fleet-tools/src/lib.rs
  CLIENT_PKI="${graph//; /$'\n'}" rust
  name="the Client's graph with ${graph}"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says the Client links a module loader" \
    grep -qF "the Client links a PKCS#11 module loader" <<< "$OUT"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
done <<'CASES'
hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [pkcs11]
hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [pkcs12,pkcs11]
hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [pkcs12]; cryptoki v0.12.1 []
CASES
branch crates/fleet-tools/src/lib.rs
CLIENT_PKI="hivevm-pki v0.1.0 (/x/crates/hivevm-pki) [pkcs11x]" rust
check "the Client's graph with hivevm-pki's [pkcs11x]: the check passes" test "$RC" -eq 0
branch crates/fleet-tools/src/lib.rs
CLIENT_PKI="cryptoki-like v0.1.0 []" rust
check "the Client's graph with a package named like cryptoki: the check passes" test "$RC" -eq 0
# A 'cargo tree' that fails gives no graph, and that must not read as a Client free of `issue`.
branch crates/fleet-tools/src/lib.rs
CLIENT_FAIL=1 rust
name="the query of the Client's graph fails"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says the query failed" grep -qF "'cargo tree -p fleet-agent' failed" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"

# --- the Client's reading of the platform's proxy settings ------------------------------------

# The Client's graph fails the run when it turns on 'system-proxy' of reqwest or
# 'client-proxy-system' of hyper-util (CLT-proxy-tunnel-in-fleet-transport §8), and names the
# package that has it; a feature whose name only begins as one of them is another feature.
while IFS= read -r http; do
  branch crates/fleet-tools/src/lib.rs
  CLIENT_HTTP="${http//; /$'\n'}" rust
  name="the Client's graph with ${http}"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says the Client reads the platform's proxy settings" \
    grep -qF "the Client reads the platform's proxy settings" <<< "$OUT"
  check "$name: it names what it found" grep -qF "in: ${http##*; }" <<< "$OUT"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
done <<'CASES'
reqwest v0.13.5 [default,system-proxy]
reqwest v0.13.5 [system-proxy]
reqwest v0.13.5 [default]; hyper-util v0.1.17 [client,client-proxy-system]
CASES
branch crates/fleet-tools/src/lib.rs
CLIENT_HTTP="reqwest v0.13.5 [default,system-proxy-extra]
hyper-util v0.1.17 [client,client-proxy]" rust
check "the Client's graph with features that only begin as the proxy's: the check passes" \
  test "$RC" -eq 0
# A graph that names no reqwest must not read as a Client that reads no proxy setting.
branch crates/fleet-tools/src/lib.rs
CLIENT_HTTP="" rust
name="the Client's graph without reqwest"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says the check cannot run" \
  grep -qF "printed no reqwest, so the check that the Client reads no" <<< "$OUT"

# --- hivevm-opamp-connect's link to hivevm-pki
# ----------------------------------------------------------

# The normal graph of hivevm-opamp-connect alone, with both sides, is read in every scope, and fails
# the run when it names hivevm-pki: hivevm-opamp-connect never links it (SEC-post-quantum-hybrid
# §2).
branch docs/a.md
rust --changed
ran "a change to a document alone" "$OPAMP_QUERY"
branch crates/fleet-tools/src/lib.rs
OPAMP_PKI="hivevm-pki v0.1.0 (/x/crates/hivevm-pki)" rust
name="hivevm-opamp-connect's graph names hivevm-pki"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says hivevm-opamp-connect links hivevm-pki" \
  grep -qF "hivevm-opamp-connect links hivevm-pki: the normal dependency graph" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"
# A crate whose name only begins with hivevm-pki is not it.
branch crates/fleet-tools/src/lib.rs
OPAMP_PKI="hivevm-pki-extra v0.1.0" rust
check "hivevm-opamp-connect's graph without hivevm-pki: the check passes" test "$RC" -eq 0
# A 'cargo tree' that fails gives no graph, and that must not read as an hivevm-opamp-connect free
# of hivevm-pki.
branch crates/fleet-tools/src/lib.rs
OPAMP_FAIL=1 rust
name="the query of hivevm-opamp-connect's graph fails"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says the query failed" grep -qF "'cargo tree -p hivevm-opamp-connect' failed" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"

# A 'cargo tree' that succeeds and prints no graph of its root must not read as a clean graph.
branch crates/fleet-tools/src/lib.rs
OPAMP_EMPTY=1 rust
name="the query of hivevm-opamp-connect's graph prints nothing"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says no graph names hivevm-opamp-connect" \
  grep -qF "printed no graph that names hivevm-opamp-connect and hivevm-tls" <<< "$OUT"
branch crates/fleet-tools/src/lib.rs
CLIENT_EMPTY=1 rust
name="the query of the Client's graph prints nothing"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says no graph names fleet-agent" \
  grep -qF "printed no graph of fleet-agent" <<< "$OUT"

# --- hivevm-transport's feature lints and its graph without a feature ---------------------------

# hivevm-transport: its four feature lints, none with post-quantum, and no lint of hivevm-tls or
# hivevm-pki.
branch crates/hivevm-transport/src/lib.rs
rust --changed
name="a change to hivevm-transport"
for f in "" response client server; do
  ran "$name" "clippy -p hivevm-transport --all-targets --locked --no-default-features --features $f -- -D warnings"
done
check "$name: no hivevm-transport lint names post-quantum" \
  test "$(grep -E '^clippy -p hivevm-transport ' <<< "$CALLS" | grep -c 'post-quantum')" -eq 0
check "$name: no hivevm-tls feature lint" \
  test "$(grep -c '^clippy -p hivevm-tls --all-targets --locked --no-default-features' <<< "$CALLS")" -eq 0

# The graph of hivevm-transport without a feature is read in every scope, and fails the run when it
# names any package but hivevm-transport.
branch docs/a.md
rust --changed
ran "a change to a document alone" "$TRANSPORT_QUERY"
for dep in "ring v0.17.14" "hivevm-tls v0.1.0 (/x/crates/hivevm-tls)" \
  "hivevm-transport-extra v0.1.0"; do
  branch crates/fleet-tools/src/lib.rs
  TRANSPORT_DEP="$dep" rust
  name="hivevm-transport's graph without a feature names $dep"
  check "$name: the check fails" test "$RC" -ne 0
  check "$name: it says hivevm-transport has a dependency" \
    grep -qF "a build of hivevm-transport without a feature has a dependency" <<< "$OUT"
  check "$name: it names the dependency" grep -qF "${dep%% *}" <<< "$OUT"
  not_ran "$name" "nextest run --workspace --locked --retries 0"
done
# The root printed again, as 'cargo tree' marks a package it printed before, is no dependency.
branch crates/fleet-tools/src/lib.rs
TRANSPORT_DEP="hivevm-transport v0.1.0 (/x/crates/hivevm-transport) (*)" rust
check "hivevm-transport's graph naming only itself: the check passes" test "$RC" -eq 0
# A 'cargo tree' that fails gives no graph, and that must not read as a crate without dependencies.
branch crates/fleet-tools/src/lib.rs
TRANSPORT_FAIL=1 rust
name="the query of hivevm-transport's graph fails"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says the query failed" grep -qF "'cargo tree -p hivevm-transport' failed" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"
# A 'cargo tree' that succeeds and prints no graph of its root must not read as a clean graph.
branch crates/fleet-tools/src/lib.rs
TRANSPORT_EMPTY=1 rust
name="the query of hivevm-transport's graph prints nothing"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says no graph names hivevm-transport" \
  grep -qF "printed no graph of hivevm-transport" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"

# --- the stamp: no git2 in a program, and hivevm-release with `build` ---------------------------

# The programs' normal graph is read in every scope, and fails the run when it names git2
# (OPS-each-program-stamps-its-version §4); a crate whose name only begins so is no git2.
branch docs/a.md
rust --changed
ran "a change to a document alone" "$PROGRAMS_QUERY"
branch crates/fleet-tools/src/lib.rs
PROGRAMS_DEP="git2 v0.22.0" rust
name="a program's normal graph names git2"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says a program links git2" grep -qF "a program links git2" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"
branch crates/fleet-tools/src/lib.rs
PROGRAMS_DEP="git2-extra v0.1.0" rust
check "a program's graph naming git2-extra: the check passes" test "$RC" -eq 0
# A 'cargo tree' that fails, or prints no graph of a program, must not read as a graph without git2.
branch crates/fleet-tools/src/lib.rs
PROGRAMS_FAIL=1 rust
name="the query of the programs' graph fails"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says the query failed" grep -qF "'cargo tree' of the programs failed" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"
branch crates/fleet-tools/src/lib.rs
PROGRAMS_EMPTY=1 rust
name="the query of the programs' graph prints nothing"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says no graph names fleet-agent" \
  grep -qF "printed no graph of fleet-agent" <<< "$OUT"
not_ran "$name" "nextest run --workspace --locked --retries 0"

# hivevm-release in scope: its tests, doctests and lint run once more with `build`, which no run
# of the selection turns on; out of scope, none of them runs.
branch crates/hivevm-release/src/lib.rs
rust --changed
name="a change to hivevm-release"
ran "$name" "nextest run -p hivevm-release --locked --features build --retries 0"
ran "$name" "test -p hivevm-release --locked --features build --doc"
ran "$name" "clippy -p hivevm-release --all-targets --locked --features build -- -D warnings"
branch crates/fleet-tools/src/lib.rs
rust --changed
name="a change to fleet-tools alone"
check "$name: no run names hivevm-release's build" \
  test "$(grep -c -- '-p hivevm-release --.*--features build' <<< "$CALLS")" -eq 0

# --- the runner of the tests -------------------------------------------------------------------

# Every test run of the pass and of hivevm-pki and hivevm-tls without the feature, in both modes,
# sees no store and no G-20 variable, though the developer's environment names them: the store
# steps and check-g20.sh run the tests those name. A store's variables are kept away by their
# prefix, so one added later is kept away too; any other variable passes.
stores='FLEET_(TEST_POSTGRES_|TEST_S3_|G20_STACK=)'
branch crates/fleet-tools/src/lib.rs
rust
check "the whole run: eight test runs see the variables" test "$(grep -c . <<< "$ENVS")" -eq 8
check "the whole run: no test run sees a store or G-20 variable" \
  test "$(grep -cE "$stores" <<< "$ENVS")" -eq 0
check "the whole run: every test run keeps every other variable" \
  test "$(grep -cvF ' FLEET_TEST_OTHER=1' <<< "$ENVS")" -eq 0
branch crates/hivevm-tls/src/lib.rs
rust --changed
check "a scoped run: four test runs see the variables" test "$(grep -c . <<< "$ENVS")" -eq 4
check "a scoped run: no test run sees a store or G-20 variable" \
  test "$(grep -cE "$stores" <<< "$ENVS")" -eq 0
check "a scoped run: every test run keeps every other variable" \
  test "$(grep -cvF ' FLEET_TEST_OTHER=1' <<< "$ENVS")" -eq 0
check "a scoped run: every cargo-nextest run passes --retries 0" \
  test "$(grep '^nextest run ' <<< "$CALLS" | grep -cv -- ' --retries 0$')" -eq 0

# A selection without a library has no doctest: 'cargo test --doc' would refuse it.
branch crates/fleet-tools/src/main.rs
git -C "$repo" rm -q crates/fleet-tools/src/lib.rs
rust --changed
name="fleet-tools without a library"
check "$name: the check passes" test "$RC" -eq 0
ran "$name" "nextest run -p fleet-tools --locked --retries 0"
check "$name: no doctest run" test "$(grep -c -- ' --doc$' <<< "$CALLS")" -eq 0

# A failing cargo-nextest run fails the check, before anything after it.
branch crates/fleet-tools/src/lib.rs
NEXTEST_FAIL=1 rust
name="a failing cargo-nextest run"
check "$name: the check fails" test "$RC" -ne 0
not_ran "$name" "test --workspace --locked --doc"
not_ran "$name" "fmt --all --check"

# Without cargo-nextest the check fails at once, names the install command, and runs no test
# under 'cargo test' instead.
branch crates/fleet-tools/src/lib.rs
NEXTEST_MISSING=1 rust
name="without cargo-nextest"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it names the install command" \
  grep -qF "cargo install --locked cargo-nextest@" <<< "$OUT"
check "$name: it runs nothing after the query" test "$CALLS" = "nextest --version"

# The configuration: no retry, and one serial group that runs one test at a time.
nextest_toml="$ROOT/.config/nextest.toml"
check ".config/nextest.toml configures no retry" \
  test "$(grep -cE '^[[:space:]]*retries[[:space:]]*=' "$nextest_toml")" -eq 0
check ".config/nextest.toml declares the serial group with max-threads = 1" \
  grep -qxE 'serial[[:space:]]*=[[:space:]]*\{[[:space:]]*max-threads[[:space:]]*=[[:space:]]*1[[:space:]]*\}' "$nextest_toml"

# One cargo-nextest version: the Dev Container's install, the two jobs', and the check's hint.
container_pin="$(grep -oE 'cargo-nextest@[0-9][^[:space:]",]*' "$ROOT/.devcontainer/devcontainer.json")"
hint_pin="$(grep -oE 'cargo-nextest@[0-9][^[:space:]"]*' "$ROOT/scripts/check-rust.sh")"
check "the Dev Container installs cargo-nextest with cargo install --locked" \
  grep -qF "cargo install --locked $container_pin" "$ROOT/.devcontainer/devcontainer.json"
check "the Dev Container pins one cargo-nextest" test "$(grep -c . <<< "$container_pin")" -eq 1
for job in checks.yml:checks ci.yml:rust; do
  job_pin="$(sed -n "/^  ${job#*:}:/,/^  [a-z0-9-]*:\$/p" "$ROOT/.github/workflows/${job%%:*}" \
    | grep -oE 'tool: cargo-nextest@[0-9][^[:space:]]*' | sed 's/^tool: //')"
  check "the $job job installs cargo-nextest at the Dev Container's version" \
    test "$job_pin" = "$container_pin"
done
check "the check names the Dev Container's version" test "$hint_pin" = "$container_pin"

# --- the callers -----------------------------------------------------------------------------

# The rust job of ci.yml runs the check without --changed, so CI runs the whole workspace, and
# nuc.toml declares it with --changed, so every run of nuc gate is scoped
# (DEV-local-gate-scopes-affected-crates §1).
check "the rust job of ci.yml runs scripts/check-rust.sh and passes no argument" \
  grep -qE '^[[:space:]]+run:[[:space:]]+bash scripts/check-rust\.sh[[:space:]]*$' \
  <(sed -n '/^  rust:/,/^  [a-z0-9-]*:$/p' "$ROOT/.github/workflows/ci.yml")
check "nuc.toml declares the check with --changed" \
  declared "Build, test and lint" bash scripts/check-rust.sh --changed
check "nuc.toml declares the self-test" declared "Rust check self-test" bash scripts/test-check-rust.sh
out="$(FLEET_GATE_SKIPS_PRODUCT=1 PATH=/nonexistent "$BASH" "$ROOT/scripts/check-rust.sh" 2>&1)"
check "the check skips where the checks job runs the gate, before anything else" \
  test "$out" = "skipped — a job of its own runs it in CI"

# --- the feature arguments under the real cargo -------------------------------------------------

# The run prints how many tests of each store skipped, as they recorded themselves, and says
# nothing of a store none of whose tests skipped.
branch crates/fleet-tools/src/lib.rs
SKIPS='s3\ta\ns3\tb\n' rust
check "the run prints how many tests of a store skipped" \
  grep -qF "2 tests of the s3 store skipped" <<< "$OUT"
check "the run says nothing of a store none of whose tests skipped" \
  test -z "$(grep -F "of the postgres store skipped" <<< "$OUT")"

# The stub cannot show how Cargo takes a feature argument. So the check runs once more on a
# workspace of path crates shaped as this repository's, under the real cargo: each 'cargo tree' it
# runs is Cargo's, and each build, check, test and lint is resolved by the real 'cargo tree' of
# the same selection and feature arguments, which refuses what Cargo refuses and builds nothing.
# The crates of the registry the checks name are path crates of the same names outside it.
real="$work/real" ext="$work/ext"
real_cargo="$(command -v cargo)"
check "cargo is on PATH for the cases under the real cargo" test -n "$real_cargo"
[[ -n "$real_cargo" ]] || summary "Rust check self-test"
# crate <dir> <name> — a crate with an empty library and the manifest's rest from stdin.
crate() {
  mkdir -p "$1/src"
  { printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n\n' "$2"; cat; } \
    > "$1/Cargo.toml"
  : > "$1/src/lib.rs"
}
for c in ml-dsa libcrux-ml-kem x509-cert git2; do crate "$ext/$c" "$c" < /dev/null; done
crate "$ext/p12-keystore" p12-keystore <<TOML
[dependencies]
x509-cert = { path = "$ext/x509-cert" }
TOML
crate "$ext/hyper-util" hyper-util <<'TOML'
[features]
client-proxy-system = []
TOML
crate "$ext/reqwest" reqwest <<TOML
[features]
default = []
system-proxy = ["hyper-util/client-proxy-system"]

[dependencies]
hyper-util = { path = "$ext/hyper-util" }
TOML
mkdir -p "$real/scripts/lib" "$real/bin"
cp "$ROOT/scripts/check-rust.sh" "$real/scripts/"
cp "$ROOT/scripts/lib/root.sh" "$real/scripts/lib/"
cp "$ROOT/scripts/lib/softhsm.sh" "$ROOT/scripts/lib/store-skips.sh" "$ROOT/scripts/lib/git.sh" \
  "$ROOT/scripts/lib/build.sh" \
  "$ROOT/scripts/lib/scope.sh" "$real/scripts/lib/"
cp "$ROOT/rust-toolchain.toml" "$real/"
{
  printf '[workspace]\nresolver = "2"\nmembers = ["crates/fleet-server-ha", '
  for m in "${members[@]}"; do printf '"crates/%s"%s' "$m" "$([[ "$m" == fleet-tools ]] || echo ', ')"; done
  printf ']\n'
} > "$real/Cargo.toml"
crate "$real/crates/hivevm-pki" hivevm-pki <<TOML
[features]
issue = []
ending = []
pkcs11 = []
pkcs12 = []
post-quantum = ["dep:ml-dsa", "dep:x509-cert"]

[dependencies]
ml-dsa = { path = "$ext/ml-dsa", optional = true }
x509-cert = { path = "$ext/x509-cert", optional = true }
TOML
crate "$real/crates/hivevm-tls" hivevm-tls <<TOML
[features]
client = []
post-quantum = ["dep:libcrux-ml-kem", "hivevm-pki/post-quantum"]

[dependencies]
hivevm-pki = { path = "../hivevm-pki", optional = true }
libcrux-ml-kem = { path = "$ext/libcrux-ml-kem", optional = true }
TOML
crate "$real/crates/hivevm-transport" hivevm-transport <<'TOML'
[features]
response = []
client = []
server = []
TOML
crate "$real/crates/hivevm-opamp" hivevm-opamp < /dev/null
crate "$real/crates/hivevm-opamp-connect" hivevm-opamp-connect <<'TOML'
[features]
client = []
server = []

[dependencies]
hivevm-opamp = { path = "../hivevm-opamp" }
hivevm-tls = { path = "../hivevm-tls" }
hivevm-transport = { path = "../hivevm-transport" }
TOML
# hivevm-release's `build` takes git2, and fleet-protocol turns it on for its build script alone, as
# OPS-each-program-stamps-its-version §4 decides.
crate "$real/crates/hivevm-release" hivevm-release <<TOML
[features]
build = ["dep:git2"]

[dependencies]
git2 = { path = "$ext/git2", optional = true }
TOML
crate "$real/crates/fleet-protocol" fleet-protocol <<TOML
[dependencies]
hivevm-pki = { path = "../hivevm-pki" }
p12-keystore = { path = "$ext/p12-keystore" }

[build-dependencies]
hivevm-release = { path = "../hivevm-release", features = ["build"] }
TOML
crate "$real/crates/hivevm-archive" hivevm-archive <<'TOML'
[features]
pack = []
TOML
# The programs' feature forwards to hivevm-pki's and hivevm-tls's, and their development
# dependencies turn it on, as SEC-post-quantum-hybrid §3 and §6 decide.
fwd='post-quantum = ["hivevm-pki/post-quantum", "hivevm-tls/post-quantum"]'
dev='[dev-dependencies]
hivevm-pki = { path = "../hivevm-pki", features = ["issue", "post-quantum"] }
hivevm-tls = { path = "../hivevm-tls", features = ["post-quantum"] }'
crate "$real/crates/fleet-server" fleet-server <<TOML
[features]
$fwd

[dependencies]
hivevm-pki = { path = "../hivevm-pki", features = ["issue"] }
hivevm-tls = { path = "../hivevm-tls" }
fleet-protocol = { path = "../fleet-protocol" }
hivevm-opamp-connect = { path = "../hivevm-opamp-connect", features = ["server"] }

$dev
TOML
crate "$real/crates/fleet-server-ha" fleet-server-ha <<TOML
[features]
$fwd

[dependencies]
hivevm-pki = { path = "../hivevm-pki" }
hivevm-tls = { path = "../hivevm-tls" }
fleet-server = { path = "../fleet-server" }
TOML
crate "$real/crates/fleet-agent" fleet-agent <<TOML
[features]
default = ["kind-a", "kind-b"]
kind-a = []
kind-b = []
$fwd

[dependencies]
hivevm-pki = { path = "../hivevm-pki" }
hivevm-tls = { path = "../hivevm-tls", features = ["client"] }
fleet-protocol = { path = "../fleet-protocol" }
hivevm-archive = { path = "../hivevm-archive" }
hivevm-opamp-connect = { path = "../hivevm-opamp-connect", features = ["client"] }
reqwest = { path = "$ext/reqwest" }

$dev
fleet-server = { path = "../fleet-server" }
TOML
crate "$real/crates/fleet-tools" fleet-tools <<TOML
[features]
$fwd

[dependencies]
hivevm-pki = { path = "../hivevm-pki", features = ["issue"] }
hivevm-tls = { path = "../hivevm-tls", features = ["client"] }
fleet-protocol = { path = "../fleet-protocol" }
hivevm-archive = { path = "../hivevm-archive" }

$dev
fleet-agent = { path = "../fleet-agent" }
TOML
crate "$real/fuzz" fleet-fuzz <<'TOML'
[dependencies]
hivevm-opamp = { path = "../crates/hivevm-opamp" }
hivevm-tls = { path = "../crates/hivevm-tls", features = ["post-quantum"] }

[workspace]
TOML
cat > "$real/bin/cargo" <<'STUB'
#!/usr/bin/env bash
# The real cargo for 'cargo tree'; for a build, check, test, run of the tests or lint, the real
# 'cargo tree' of its selection and feature arguments, once per run for each set of them;
# formatting and the query for cargo-nextest answer as installed.
echo "$*" >> "$CARGO_CALLS"
case "$*" in
  "tree "*) exec "$REAL_CARGO" "$@" ;;
  "fmt "* | "nextest --version") exit 0 ;;
esac
args=("$@") kept=()
for ((i = 1; i < ${#args[@]}; i++)); do
  case "${args[i]}" in
    --) break ;;
    -p | --features | --manifest-path) kept+=("${args[i]}" "${args[i + 1]}"); i=$((i + 1)) ;;
    --workspace | --no-default-features | --all-features | --locked) kept+=("${args[i]}") ;;
  esac
done
grep -qxF -- "${kept[*]}" "$CARGO_SEEN" 2>/dev/null && exit 0
"$REAL_CARGO" tree "${kept[@]}" --target all --prefix none > /dev/null || exit
echo "${kept[*]}" >> "$CARGO_SEEN"
STUB
chmod +x "$real/bin/cargo"
# real_env <command...> — the command in the fixture, with the real cargo's homes, offline.
real_env() {
  (cd "$real" && env -i PATH="$real/bin:$PATH" HOME="$work" \
    RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
    CARGO_NET_OFFLINE=true CARGO_TARGET_DIR="$work/real-target" REAL_CARGO="$real_cargo" \
    CARGO_CALLS="$calls" CARGO_SEEN="$work/real-seen" "$@")
}
real_env "$real_cargo" generate-lockfile --offline -q
real_env "$real_cargo" generate-lockfile --offline -q --manifest-path fuzz/Cargo.toml
git -C "$real" init -q -b main
g "$real" add -A
g "$real" commit -q -m init
# real_rust [args...] — run the copy in that fixture; sets OUT, RC and CALLS as rust does.
real_rust() {
  : > "$calls"
  : > "$work/real-seen"
  OUT="$(real_env bash scripts/check-rust.sh "$@" 2>&1)"
  RC=$?
  CALLS="$(cat "$calls")"
}

real_rust
name="the whole run under the real cargo"
check "$name: the check passes" test "$RC" -eq 0
((RC == 0)) || tail -n 20 <<< "$OUT" | sed 's/^/    /' >&2
check "$name: it runs the graph with the programs' feature" grep -qxF -- "$PQ_QUERY" <<< "$CALLS"
check "$name: it runs hivevm-pki's tests without the feature" \
  grep -qxF "nextest run -p hivevm-pki --locked --no-default-features --features ending,issue,pkcs11,pkcs12 --retries 0" <<< "$CALLS"
check "$name: it runs the programs' graph" grep -qxF -- "$PROGRAMS_QUERY" <<< "$CALLS"
check "$name: it runs hivevm-release's tests with build" \
  grep -qxF "nextest run -p hivevm-release --locked --features build --retries 0" <<< "$CALLS"
# The graph with the programs' feature has it on where they forward it, and the default graph not.
read -r -a query <<< "$PQ_QUERY"
pq_graph="$(real_env "$real_cargo" "${query[@]}" 2>&1)"
read -r -a query <<< "$DEFAULT_QUERY"
default_graph="$(real_env "$real_cargo" "${query[@]}" 2>&1)"
for c in ml-dsa libcrux-ml-kem; do
  check "the real graph with the programs' feature names $c" grep -q "^$c " <<< "$pq_graph"
  check "the real default graph names no $c" test "$(grep -c "^$c " <<< "$default_graph")" -eq 0
done
# A scope under the real cargo: a change to fleet-tools, which no crate depends on.
g "$real" switch -q -c feature
echo '// changed' >> "$real/crates/fleet-tools/src/lib.rs"
real_rust --changed
name="a run scoped to a change of fleet-tools under the real cargo"
check "$name: the check passes" test "$RC" -eq 0
((RC == 0)) || tail -n 20 <<< "$OUT" | sed 's/^/    /' >&2
# The real cargo writes its wait for the package cache's lock first when a check beside this
# self-test in nuc gate holds it; that line is cargo's, not the check's.
check "$name: the first line names the affected crate" \
  test "$(grep -v '^ *Blocking waiting for file lock' <<< "$OUT" | head -n 1)" \
  = "check-rust: affected crates: fleet-tools; CI runs the whole workspace."
git -C "$real" checkout -q -- .
# A feature the check names that a crate does not declare fails the run with Cargo's refusal, here
# that of a program's feature in the graph.
sed -i.orig '/^post-quantum = /d' "$real/crates/fleet-tools/Cargo.toml"
rm "$real/crates/fleet-tools/Cargo.toml.orig"
real_rust
name="fleet-tools without its feature post-quantum under the real cargo"
check "$name: the check fails" test "$RC" -ne 0
check "$name: Cargo's refusal names the feature" \
  grep -qF "post-quantum" <<< "$(grep -i error <<< "$OUT")"
check "$name: the run ends at the graph with the programs' feature" \
  test "$(tail -n 1 <<< "$CALLS")" = "$PQ_QUERY"
git -C "$real" checkout -q -- crates/fleet-tools/Cargo.toml
# A program that takes hivevm-release with `build` as a normal dependency links git2, and the real
# graph shows it.
printf '\n[dependencies.hivevm-release]\npath = "../hivevm-release"\nfeatures = ["build"]\n' \
  >> "$real/crates/fleet-server-ha/Cargo.toml"
real_env "$real_cargo" generate-lockfile --offline -q
real_rust
name="fleet-server-ha with hivevm-release's build as a dependency under the real cargo"
check "$name: the check fails" test "$RC" -ne 0
check "$name: it says a program links git2" grep -qF "a program links git2" <<< "$OUT"
check "$name: the run ends at the programs' graph" test "$(tail -n 1 <<< "$CALLS")" = "$PROGRAMS_QUERY"
git -C "$real" checkout -q -- crates/fleet-server-ha/Cargo.toml Cargo.lock
# The stand-in refuses what Cargo refuses of a lint: so the lints per feature of the whole run
# above were resolved, not only answered.
sed -i.orig '/^response = /d' "$real/crates/hivevm-transport/Cargo.toml"
rm "$real/crates/hivevm-transport/Cargo.toml.orig"
: > "$calls"
: > "$work/real-seen"
out="$(real_env cargo clippy -p hivevm-transport --all-targets --locked --no-default-features \
  --features response -- -D warnings 2>&1)"
check "the stand-in for a lint refuses a feature the crate does not declare" \
  grep -qF "response" <<< "$(grep -i error <<< "$out")"
git -C "$real" checkout -q -- crates/hivevm-transport/Cargo.toml

# --- the stub's answers -------------------------------------------------------------------------

# Every 'cargo tree' query the check ran in the cases above had its answer in the stub. A query
# added to the check without one is named here, whatever the cases before made of its refusal.
check "the stub answers every 'cargo tree' query of the check" test ! -s "$work/unanswered"
if [[ -s "$work/unanswered" ]]; then
  sort -u "$work/unanswered" | sed 's/^/    no answer in the stub: cargo /' >&2
fi

summary "Rust check self-test"
