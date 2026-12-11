#!/usr/bin/env bash
#
# Self-test of the crates scripts/check-client-platform.sh tests on macOS and Windows, and of the
# runs of the default build of fleet-pki and fleet-tls.
# Verifies: DEV-post-quantum-in-tls-pki
#
# Each case writes a Cargo workspace of empty library crates under a temporary directory and runs
# the check with --list against it, which prints the crates it would test and runs nothing. The
# Client's crate is fleet-agent; it reaches the others by normal, build, target-specific and
# dev-dependencies, and the Server's crate by a dev-dependency only. A case then lists this
# repository's own workspace. Only Cargo is needed. The fixture cases need no network, since every
# dependency is a path; that case reads this repository's resolve, which a cold cache fetches.
#
# The last cases run the check without --list on a fixture whose Client reaches fleet-pki and
# fleet-tls, with stubs of 'uname', 'rustup' and 'cargo-xwin' first on PATH and a stub 'cargo'
# that hands 'cargo tree' to the real one and records every other command. They assert the
# commands the check runs as on macOS, on Windows and on Linux, and its refusal without
# cargo-nextest. A case reads that the jobs client-windows and client-macos of checks.yml install
# the cargo-nextest the Dev Container pins.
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

# The commands the check runs, with the stubs below first on PATH. The stub 'cargo' hands 'tree'
# and 'generate-lockfile' to the real Cargo, STUB_CARGO, and records every other command, one a
# line, in STUB_LOG; it fails 'nextest --version' when STUB_NO_NEXTEST is set. 'uname' prints
# STUB_UNAME.
stubs="$work/stubs"
mkdir -p "$stubs"
cat > "$stubs/cargo" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  tree|generate-lockfile) exec "$STUB_CARGO" "$@" ;;
esac
[[ "$*" == "nextest --version" && -n "${STUB_NO_NEXTEST-}" ]] && exit 1
printf '%s\n' "$*" >> "$STUB_LOG"
STUB
cat > "$stubs/uname" <<'STUB'
#!/usr/bin/env bash
echo "$STUB_UNAME"
STUB
printf '#!/usr/bin/env bash\necho x86_64-pc-windows-msvc\n' > "$stubs/rustup"
printf '#!/usr/bin/env bash\nexit 0\n' > "$stubs/cargo-xwin"
chmod +x "$stubs"/*

# run_on <uname> <workspace> [<variable>=<value>...] — runs the check on the workspace as on that
# system, its commands in $work/log and its exit status in $status.
run_on() {
  local name="$1" w="$2"
  shift 2
  : > "$work/log"
  status=0
  env PATH="$stubs:$PATH" STUB_CARGO="$(command -v cargo)" STUB_LOG="$work/log" \
    STUB_UNAME="$name" "$@" bash "$CHECK" --root "$w" \
    > "$work/stdout" 2> "$work/stderr" || status=$?
}

# ran <case> <command> — the check ran exactly this command.
ran() {
  check "$1" grep -qxF -- "$2" "$work/log"
  grep -qxF -- "$2" "$work/log" || { echo "    want: $2; ran:"; sed 's/^/    /' "$work/log"; } >&2
}

w="$(workspace defaults)"
member "$w" fleet-pki
member "$w" fleet-tls
member "$w" fleet-agent dependencies opamp dependencies fleet-core dependencies fleet-util \
  dependencies fleet-pki dependencies fleet-tls dev-dependencies fleet-server
close "$w"

for os in Darwin MINGW64_NT-10.0-20348; do
  run_on "$os" "$w"
  check "on $os the check passes" test "$status" -eq 0
  for d in fleet-pki:issue fleet-tls:client; do
    c="${d%%:*}" f="${d#*:}"
    ran "on $os $c is linted on its own without a feature" \
      "clippy -p $c --all-targets --locked --no-default-features --features  -- -D warnings"
    ran "on $os $c is linted on its own with $f alone" \
      "clippy -p $c --all-targets --locked --no-default-features --features $f -- -D warnings"
    ran "on $os $c is tested on its own with $f alone, under cargo-nextest without a retry" \
      "nextest run -p $c --locked --no-default-features --features $f --retries 0"
    ran "on $os the doctests of $c run on their own with $f alone" \
      "test -p $c --locked --no-default-features --features $f --doc"
  done
done

run_on Linux "$w"
check "on Linux the check passes" test "$status" -eq 0
for d in fleet-pki:issue fleet-tls:client; do
  c="${d%%:*}" f="${d#*:}"
  ran "on Linux $c is linted for Windows on its own without a feature" \
    "xwin clippy -p $c --all-targets --locked --no-default-features --features  --target x86_64-pc-windows-msvc -- -D warnings"
  ran "on Linux $c is linted for Windows on its own with $f alone" \
    "xwin clippy -p $c --all-targets --locked --no-default-features --features $f --target x86_64-pc-windows-msvc -- -D warnings"
done
check "on Linux the check runs no test, which scripts/check-rust.sh runs" \
  test -z "$(grep -E '^(test|nextest) ' "$work/log")"

run_on Darwin "$w" STUB_NO_NEXTEST=1
check "without cargo-nextest the check fails" test "$status" -ne 0
check "without cargo-nextest the check names its install command" \
  grep -qF "cargo install --locked cargo-nextest@" "$work/stderr"
check "without cargo-nextest the check runs nothing" test ! -s "$work/log"

w="$(workspace nodefaults)"
close "$w"
run_on Darwin "$w"
check "a Client that reaches neither fleet-pki nor fleet-tls builds neither on its own" \
  test -z "$(grep -E -- '-p fleet-(pki|tls) ' "$work/log")"

# The Client's jobs install the cargo-nextest the Dev Container pins, and the check's hint names
# it (DEV-tests-run-by-nextest §5).
container_pin="$(grep -oE 'cargo-nextest@[0-9][^[:space:]",]*' "$ROOT/.devcontainer/devcontainer.json")"
for job in client-windows client-macos; do
  job_pin="$(sed -n "/^  $job:/,/^  [a-z0-9-]*:\$/p" "$ROOT/.github/workflows/checks.yml" \
    | grep -oE 'tool: cargo-nextest@[0-9][^[:space:]]*' | sed 's/^tool: //')"
  check "the job $job installs cargo-nextest at the Dev Container's version" \
    test -n "$container_pin" -a "$job_pin" = "$container_pin"
done
check "the check's hint names the Dev Container's cargo-nextest" \
  test "$(grep -oE 'cargo-nextest@[0-9][^[:space:]"]*' "$CHECK")" = "$container_pin"

summary "Client platform check self-test"
