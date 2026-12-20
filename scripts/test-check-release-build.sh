#!/usr/bin/env bash
#
# Self-test of scripts/check-release-build.sh and its changed mode. Verifies: DEV-local-pq-tests-what-differs
#
# Each case runs a copy of the check in a throwaway git repository: a workspace of eleven crates
# named as this repository's, and a stub `cargo` first on PATH. The stub writes each command it
# receives to a file and answers the query of the workspace's graph with a fixed resolve, the graph
# of this repository's crates: without development dependencies when asked without them, where
# fleet-server and fleet-agent do not link each other, and with them, where they test against each
# other, when asked with them. So a skip for a change in a development dependency rests on what the
# check asks Cargo for. A case changes paths on a branch, runs the check for one program, and asserts
# whether the stub received the release build and the first line the check printed. Nothing is
# built. Cases also hold that the check runner passes --changed to the check only in its own
# changed mode, and that the `ci.yml` workflow runs the check without it.
#
# Inputs: scripts/check-release-build.sh scripts/lib/ scripts/check-all.sh .github/workflows/ci.yml
#
# Usage:
#     scripts/test-check-release-build.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
# The copies here run outside any run of the gate, so none waits for its builds.
unset NUC_GATE_LOCK_HOLDER CHECK_ALL_LOCK_HOLDER

# g <dir> <git args...> — git in the fixture with an identity, so that commits need no config.
g() {
  local dir="$1"; shift
  fixture "$dir"
  git -C "$dir" -c user.name=t -c user.email=t@example.invalid "$@"
}

GRAPH_QUERY="tree --workspace --locked -e normal,build --target all --all-features --depth 1 --no-dedupe --prefix depth --format {p}"

repo="$work/repo"
mkdir -p "$repo/scripts/lib" "$repo/bin" "$repo/.cargo" "$repo/docs" "$repo/config"
cp "$ROOT/scripts/check-release-build.sh" "$repo/scripts/"
cp "$ROOT/scripts/lib/root.sh" "$ROOT/scripts/lib/git.sh" "$ROOT/scripts/lib/scope.sh" \
  "$ROOT/scripts/lib/build.sh" "$repo/scripts/lib/"
members=(hivevm-pki hivevm-tls hivevm-transport hivevm-opamp hivevm-opamp-connect fleet-core fleet-unpack fleet-server fleet-server-ha fleet-agent fleet-tools)
{
  printf '[workspace]\nmembers = ['
  for m in "${members[@]}"; do printf '"crates/%s"%s' "$m" "$([[ "$m" == fleet-tools ]] || echo ', ')"; done
  printf ']\n'
} > "$repo/Cargo.toml"
for m in "${members[@]}"; do
  mkdir -p "$repo/crates/$m/src"
  printf '[package]\nname = "%s"\n' "$m" > "$repo/crates/$m/Cargo.toml"
  printf '//! %s\n' "$m" > "$repo/crates/$m/src/lib.rs"
done
# fleet-agent compiles in a file outside its directory.
printf 'pub const X: &str = include_str!("../../../config/x.toml");\n' >> "$repo/crates/fleet-agent/src/lib.rs"
: > "$repo/config/x.toml"
: > "$repo/Cargo.lock"
: > "$repo/rust-toolchain.toml"
: > "$repo/.cargo/config.toml"
: > "$repo/docs/a.md"
# The resolve without development dependencies, as 'cargo tree' prints the graph query.
{
  echo "0hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)"
  echo "1ring v0.17.14"
  echo "0hivevm-tls v0.1.0 (@ROOT@/crates/hivevm-tls)"
  echo "1hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)"
  echo "0hivevm-transport v0.1.0 (@ROOT@/crates/hivevm-transport)"
  echo "0hivevm-opamp v0.20.0 (@ROOT@/crates/hivevm-opamp)"
  echo "0hivevm-opamp-connect v0.1.0 (@ROOT@/crates/hivevm-opamp-connect)"
  echo "1hivevm-opamp v0.20.0 (@ROOT@/crates/hivevm-opamp)"
  echo "1hivevm-tls v0.1.0 (@ROOT@/crates/hivevm-tls)"
  echo "1hivevm-transport v0.1.0 (@ROOT@/crates/hivevm-transport)"
  echo "0fleet-core v0.8.11 (@ROOT@/crates/fleet-core)"
  echo "1hivevm-pki v0.1.0 (@ROOT@/crates/hivevm-pki)"
  echo "0fleet-unpack v0.8.11 (@ROOT@/crates/fleet-unpack)"
  echo "1fleet-core v0.8.11 (@ROOT@/crates/fleet-core)"
  echo "0fleet-server v0.8.11 (@ROOT@/crates/fleet-server)"
  for d in fleet-core fleet-unpack hivevm-opamp hivevm-opamp-connect; do echo "1$d v0.8.11 (@ROOT@/crates/$d)"; done
  echo "0fleet-server-ha v0.8.11 (@ROOT@/crates/fleet-server-ha)"
  echo "1fleet-server v0.8.11 (@ROOT@/crates/fleet-server)"
  echo "0fleet-agent v0.8.11 (@ROOT@/crates/fleet-agent)"
  for d in fleet-core hivevm-opamp hivevm-opamp-connect; do echo "1$d v0.8.11 (@ROOT@/crates/$d)"; done
  echo "0fleet-tools v0.8.11 (@ROOT@/crates/fleet-tools)"
  echo "1fleet-core v0.8.11 (@ROOT@/crates/fleet-core)"
} > "$work/graph"
# The same resolve with the development dependencies: fleet-server and fleet-agent test against
# each other.
sed -e '/^0fleet-server /a 1fleet-agent v0.8.11 (@ROOT@/crates/fleet-agent)' \
  -e '/^0fleet-agent /a 1fleet-server v0.8.11 (@ROOT@/crates/fleet-server)' "$work/graph" > "$work/graph-dev"
cat > "$repo/bin/cargo" <<'STUB'
#!/bin/sh
echo "$*" >> "$CARGO_CALLS"
case "$*" in
  *"--depth 1"*"dev"* | *"dev"*"--depth 1"*) sed "s|@ROOT@|$PWD|g" "$CARGO_GRAPH-dev" ;;
  *"--depth 1"*) sed "s|@ROOT@|$PWD|g" "$CARGO_GRAPH" ;;
esac
exit 0
STUB
chmod +x "$repo/bin/cargo"
git -C "$repo" init -q -b main
g "$repo" add -A
g "$repo" commit -q -m init
calls="$work/calls"

# branch <path>... — the branch 'feature' from main, with each path changed, a new one untracked.
branch() {
  local p
  g "$repo" switch -q -f -C feature main
  git -C "$repo" clean -q -fd -e bin
  for p in "$@"; do
    mkdir -p "$repo/$(dirname "$p")"
    echo '# changed' >> "$repo/$p"
  done
}

# release <args...> — run the copy in the fixture, from the directory $FROM, else the fixture.
# Sets OUT, RC and CALLS.
release() {
  : > "$calls"
  OUT="$(cd "${FROM:-$repo}" && env -i PATH="$repo/bin:$PATH" HOME="$work" CARGO_CALLS="$calls" \
    CARGO_GRAPH="$work/graph" bash "$repo/scripts/check-release-build.sh" "$@" 2>&1)"
  RC=$?
  CALLS="$(cat "$calls")"
}

# builds <case> <program> / skips <case> <program> — the stub received the release build, or not.
builds() { check "$1: builds $2" grep -qxF -- "build -p $2 --release --locked --features post-quantum" <<< "$CALLS"; }
skips() { check "$1: skips $2" test "$(grep -c '^build ' <<< "$CALLS")" -eq 0; }

# --- the whole build ---------------------------------------------------------------------------

branch docs/a.md
release fleet-agent
check "without --changed, the check passes" test "$RC" -eq 0
builds "without --changed" fleet-agent
check "without --changed, the graph is not read" test "$(grep -c -- '--depth 1' <<< "$CALLS")" -eq 0

for path in Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml \
  scripts/check-release-build.sh scripts/lib/root.sh scripts/lib/git.sh scripts/lib/scope.sh \
  scripts/lib/build.sh; do
  branch "$path"
  release --changed fleet-server
  check "a change to $path: the check passes" test "$RC" -eq 0
  builds "a change to $path" fleet-server
  check "a change to $path: the first line says why" \
    test "$(head -n 1 <<< "$OUT")" = "check-release-build: builds fleet-server, as $path changed."
done

g "$repo" switch -q -f main
release --changed fleet-agent
builds "on main" fleet-agent
check "on main, the first line says so" \
  test "$(head -n 1 <<< "$OUT")" = "check-release-build: builds fleet-agent, as the checkout is on main."

g "$repo" switch -q -f -C feature main
g "$repo" branch -q -m main trunk
release --changed fleet-agent
builds "without a merge base" fleet-agent
check "without a merge base, the first line says so" \
  test "$(head -n 1 <<< "$OUT")" = "check-release-build: builds fleet-agent, as no merge base with origin/main or main."
g "$repo" branch -q -m trunk main

# --- the crates a program links ----------------------------------------------------------------

# Program|changed crate|builds or skips: the program's crate, a crate it links directly or
# transitively, a crate only the other program links, and one neither links.
while IFS='|' read -r program crate verdict; do
  branch "crates/$crate/src/lib.rs"
  release --changed "$program"
  name="$program, a change to $crate"
  check "$name: the check passes" test "$RC" -eq 0
  if [[ "$verdict" == builds ]]; then
    builds "$name" "$program"
    check "$name: the first line names the changed crate" \
      test "$(head -n 1 <<< "$OUT")" = "check-release-build: builds $program, as $crate changed; CI builds every program."
  else
    skips "$name" "$program"
    check "$name: the first line says CI builds it" \
      test "$(head -n 1 <<< "$OUT")" = "check-release-build: skips $program, as no crate it links changed; CI builds it."
  fi
  check "$name: the graph is read without development dependencies" grep -qxF -- "$GRAPH_QUERY" <<< "$CALLS"
done <<'TABLE'
fleet-agent|fleet-agent|builds
fleet-agent|hivevm-opamp|builds
fleet-agent|hivevm-opamp-connect|builds
fleet-agent|hivevm-pki|builds
fleet-agent|hivevm-transport|builds
fleet-agent|fleet-unpack|skips
fleet-agent|fleet-server|skips
fleet-agent|fleet-tools|skips
fleet-server|fleet-server|builds
fleet-server|hivevm-opamp-connect|builds
fleet-server|fleet-unpack|builds
fleet-server|hivevm-tls|builds
fleet-server|fleet-agent|skips
fleet-server|fleet-tools|skips
fleet-server|fleet-server-ha|skips
fleet-server-ha|fleet-server-ha|builds
fleet-server-ha|fleet-server|builds
fleet-server-ha|hivevm-tls|builds
fleet-server-ha|fleet-agent|skips
TABLE

# A file outside every crate that a program compiles in changes it; a document changes nothing.
SKIPS="check-release-build: skips PROGRAM, as no crate it links changed; CI builds it."
branch config/x.toml
release --changed fleet-agent
check "a file fleet-agent compiles in: the check passes" test "$RC" -eq 0
builds "a file fleet-agent compiles in" fleet-agent
check "a file fleet-agent compiles in: the first line names fleet-agent" \
  test "$(head -n 1 <<< "$OUT")" = "check-release-build: builds fleet-agent, as fleet-agent changed; CI builds every program."
branch docs/a.md
for program in fleet-agent fleet-server fleet-server-ha; do
  release --changed "$program"
  check "a document alone, $program: the check passes" test "$RC" -eq 0
  skips "a document alone" "$program"
  check "a document alone, $program: the first line says CI builds it" \
    test "$(head -n 1 <<< "$OUT")" = "${SKIPS/PROGRAM/$program}"
done

# --root from another directory reads the fixture's changes, in either order of the options.
branch crates/hivevm-opamp/src/lib.rs
for args in "--root $repo --changed fleet-agent" "--changed --root $repo fleet-agent"; do
  # shellcheck disable=SC2086 # one argument per word
  FROM="$work" release $args
  check "from another directory, $args: the check passes" test "$RC" -eq 0
  builds "from another directory, $args" fleet-agent
  check "from another directory, $args: the first line names hivevm-opamp" \
    test "$(head -n 1 <<< "$OUT")" = "check-release-build: builds fleet-agent, as hivevm-opamp changed; CI builds every program."
done
branch crates/fleet-tools/src/lib.rs
FROM="$work" release --root "$repo" --changed fleet-agent
check "from another directory, a change to fleet-tools: the check passes" test "$RC" -eq 0
skips "from another directory, a change to fleet-tools" fleet-agent

# The macOS runner of the release-build job parses the script under bash 3.2, the branch of the
# changed mode included, which it does not run: the script's own text holds no syntax of bash 4.
# Its comments aside, it names no '-v' test, no associative array, and no mapfile or readarray.
code="$(grep -v '^[[:space:]]*#' "$ROOT/scripts/check-release-build.sh")"
check "the script's own text holds no '-v' test of bash 4.2" \
  test "$(grep -cE '\[\[[^]]*[[:space:]]-v[[:space:]]' <<< "$code")" -eq 0
check "the script's own text holds no associative array" \
  test "$(grep -cE '(declare|local|typeset)[[:space:]]+-[A-Za-z]*A' <<< "$code")" -eq 0
check "the script's own text holds no mapfile or readarray" \
  test "$(grep -cwE 'mapfile|readarray' <<< "$code")" -eq 0

# An argument the check does not read fails it with 2, in either mode.
release --changed
check "--changed without a program exits 2" test "$RC" -eq 2
release --changed fleet-tools
check "--changed with another package exits 2" test "$RC" -eq 2

# --- the callers -----------------------------------------------------------------------------

# The ci.yml workflow runs the check without --changed, so CI builds every program.
wf="$ROOT/.github/workflows/ci.yml"
check "ci.yml runs the release builds by their lines of the runner, and passes no argument" \
  grep -qE 'run:[[:space:]]+bash scripts/check-all\.sh --only "\$\{\{ matrix\.check \}\}"[[:space:]]*$' "$wf"
for program in fleet-agent fleet-server fleet-server-ha; do
  label="$(sed -n "s/^run \"\([^\"]*\)\" scripts\/check-release-build\.sh --changed $program\$/\1/p" "$ROOT/scripts/check-all.sh")"
  check "ci.yml builds $program" grep -qF -- "check: $label, " "$wf"
done

# The check runner passes --changed to the check in its own changed mode, and only then: a copy of
# the runner whose scripts are stubs that print their arguments.
runner="$work/runner"
mkdir -p "$runner/scripts/lib"
cp "$ROOT/scripts/check-all.sh" "$runner/scripts/"
cp "$ROOT/scripts/lib/git.sh" "$ROOT/scripts/lib/bash.sh" "$ROOT/scripts/lib/host.sh" "$runner/scripts/lib/"
while IFS= read -r line; do
  [[ "$line" =~ ^[[:space:]]*run[[:space:]]+\"[^\"]*\"[[:space:]]+(scripts/[A-Za-z0-9._-]+\.sh) ]] || continue
  printf '#!/usr/bin/env bash\necho "RAN %s $*"\n' "${BASH_REMATCH[1]}" > "$runner/${BASH_REMATCH[1]}"
done < "$ROOT/scripts/check-all.sh"
git -C "$runner" init -q -b main
g "$runner" add -A
g "$runner" commit -q -m init
g "$runner" switch -q -c feature
out="$(env -u CI CHECK_ALL_LOCK="$work/lock" bash "$runner/scripts/check-all.sh" --changed 2>&1)"
for program in fleet-agent fleet-server fleet-server-ha; do
  check "the runner in changed mode passes --changed for $program" \
    grep -qE "RAN scripts/check-release-build\.sh --changed $program\$" <<< "$out"
done
out="$(env -u CI CHECK_ALL_LOCK="$work/lock" bash "$runner/scripts/check-all.sh" 2>&1)"
for program in fleet-agent fleet-server fleet-server-ha; do
  check "the runner without --changed builds $program without it" \
    grep -qE "RAN scripts/check-release-build\.sh $program\$" <<< "$out"
done

summary "Release build check self-test"
