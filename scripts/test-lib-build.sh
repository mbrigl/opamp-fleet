#!/usr/bin/env bash
#
# Self-test of scripts/lib/build.sh, what a script that builds with Cargo does first in a run of
# the gate.
#
# Each case runs a small script that sources the library and calls enter_build in a throwaway
# repository, beneath a process that stands for the run that holds the gate's lock, as 'nuc gate'
# and scripts/check-all.sh name it. The cases assert:
#
#   - a disk with less than FLEET_MIN_FREE_GB stops the build before it starts and names what is
#     free and where, a later build of the run stops too, and enough space says nothing;
#   - a checkout that builds into a target directory outside it, or into its own beside a linked
#     worktree, has its tracked files touched once a run, and any other checkout is left as it is;
#   - two builds run beside each other, and a check that asks to be alone runs beside none;
#   - outside a run, and in CI, nothing of it happens.
#
# Verifies: NUC-checks-are-bash
# Inputs: scripts/lib/
#
# Usage:
#     scripts/test-lib-build.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
unset CARGO_TARGET_DIR NUC_GATE_LOCK_HOLDER CHECK_ALL_LOCK_HOLDER CI
export FLEET_MIN_FREE_GB=0

# g <dir> <git args...> — git in the fixture with an identity, so that commits need no config.
g() {
  local dir="$1"; shift
  fixture "$dir"
  git -C "$dir" -c user.name=t -c user.email=t@example.invalid "$@"
}

# check <name> <command...> — a case that passes when the command succeeds.
check() {
  local name="$1"; shift
  if "$@"; then passed=$((passed + 1)); else failed=$((failed + 1)); echo "FAIL: $name" >&2; fi
}

# A run is named by the process that holds the gate's lock, so each run of a case is a process.
holders=()
trap 'kill "${holders[@]}" 2>/dev/null; rm -rf "$work"' EXIT
new_run() { sleep 600 & holders+=("$!"); run="$!"; disown "$!"; }

# repo <name> — a repository with a script that builds: it enters, then runs its second argument.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/scripts/lib" "$dir/src"
  cp "$ROOT/scripts/lib/build.sh" "$dir/scripts/lib/"
  cat > "$dir/scripts/b.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/lib/build.sh
enter_build "${1:-beside}"
eval "${2:-}"
echo BUILT
EOF
  echo a > "$dir/src/a.rs"
  echo b > "$dir/src/gone.rs"
  git -C "${dir:?}" init -q -b main
  g "$dir" add -A
  g "$dir" commit -q -m init
  echo x > "$dir/src/untracked.rs"
  rm "$dir/src/gone.rs"
  echo "$dir"
}
# build <dir> [env...] — one build of the current run.
build() { local d="$1"; shift; out="$(env NUC_GATE_LOCK_HOLDER="$run" "$@" bash "$d/scripts/b.sh" 2>&1)"; rc=$?; }

# --- space -----------------------------------------------------------------------------------

d="$(repo disk)"; new_run
build "$d" FLEET_MIN_FREE_GB=20 BUILD_FREE_GB=19 CARGO_TARGET_DIR="$d/target"
check "one GB below the threshold stops the build" test "$rc" -eq 1
check "and it has not built" test -z "$(grep BUILT <<< "$out")"
check "and says what is free and where" grep -qF "only 19 GB free on the file system of $d/target" <<< "$out"
build "$d" FLEET_MIN_FREE_GB=20 BUILD_FREE_GB=20
check "a later build of that run stops too, whatever is free by then" test "$rc" -eq 1
new_run; build "$d" FLEET_MIN_FREE_GB=20 BUILD_FREE_GB=20
check "enough space passes" test "$rc" -eq 0
check "and says nothing" test "$out" = BUILT
new_run; build "$d" FLEET_MIN_FREE_GB=08 BUILD_FREE_GB=7
check "a threshold of 08 is eight GB" grep -qF "needs 8 GB" <<< "$out"
new_run; build "$d" FLEET_MIN_FREE_GB=999999999 CARGO_TARGET_DIR=rel/../t/target
check "df is read, against an absolute target directory" \
  grep -qF "GB free on the file system of $d/t/target" <<< "$out"
new_run; build "$d" FLEET_MIN_FREE_GB=lots
check "a threshold that is no number is refused" \
  test "$rc" -eq 1 -a -n "$(grep -F "FLEET_MIN_FREE_GB must be a number" <<< "$out")"
# shellcheck disable=SC2031 # the runs above set it in their own environment
out="$(FLEET_MIN_FREE_GB=20 BUILD_FREE_GB=1 bash "$d/scripts/b.sh" 2>&1)"
check "a script started by hand reads no disk" test "$out" = BUILT
new_run; build "$d" FLEET_MIN_FREE_GB=20 BUILD_FREE_GB=1 CI=true
check "a job of CI reads no disk" test "$out" = BUILT
build "$d" NUC_GATE_LOCK_HOLDER= CHECK_ALL_LOCK_HOLDER="$run" FLEET_MIN_FREE_GB=20 BUILD_FREE_GB=1
check "a run of scripts/check-all.sh counts as one of nuc gate does" test "$rc" -eq 1

# --- touch -----------------------------------------------------------------------------------

# touched <name> <yes or no> [env...] — a new run's first build touches the tracked files, or not.
touched() {
  local name="$1" want="$2" saw=no
  shift 2
  touch -t 200001010000 "$d/src/a.rs" "$d/src/untracked.rs"
  touch -t 200101010000 "$work/stamp"
  build "$d" "$@"
  [[ "$d/src/a.rs" -nt "$work/stamp" ]] && saw=yes
  check "$name: the build passes" test "$rc" -eq 0
  check "$name: the tracked files are touched: $want" test "$saw" = "$want"
  check "$name: an untracked file is left as it is" test ! "$d/src/untracked.rs" -nt "$work/stamp"
  check "$name: a deleted file is not made again" test ! -e "$d/src/gone.rs"
}
d="$(repo touch)"
new_run; touched "a target directory outside the checkout" yes CARGO_TARGET_DIR="$work/shared/target"
check "and the build says why" grep -qF "lies outside the checkout" <<< "$out"
touched "a second build of that run" no CARGO_TARGET_DIR="$work/shared/target"
new_run; touched "the checkout's own target directory, given" no CARGO_TARGET_DIR=../touch/./target
new_run; touched "no target directory given" no
g "$d" worktree add -q "$work/linked" -b linked
new_run; touched "a linked worktree beside the checkout" yes
check "and the build names the other worktree" grep -qF "another worktree of the repository" <<< "$out"
g "$d" worktree remove "$work/linked"
if command -v cargo > /dev/null 2>&1; then
  printf '[package]\nname = "t"\nversion = "0.0.0"\nedition = "2021"\n' > "$d/Cargo.toml"
  mkdir -p "$d/.cargo"; printf '[build]\ntarget-dir = "%s/configured"\n' "$work" > "$d/.cargo/config.toml"
  : > "$d/src/lib.rs"
  new_run; touched "a target directory that build.target-dir sets outside the checkout" yes
  check "and the build names it" grep -qF "$work/configured lies outside" <<< "$out"
fi

# --- alone -----------------------------------------------------------------------------------

# Each build notes a marker while it runs, waits until it sees another's or 2 s have passed, and
# says whether it saw one. Only builds kept apart wait the bound out.
if command -v flock > /dev/null 2>&1; then
  # shellcheck disable=SC2016 # the fixture script's variables
  meet='touch m.$$; i=0; while (($(ls m.* | wc -l) < 2 && i < 40)); do sleep 0.05; i=$((i + 1)); done; (($(ls m.* | wc -l) < 2)) || echo MET; sleep 0.2; rm m.$$'
  # pair <first> <second> — how many of two builds started together met the other.
  pair() {
    local a
    NUC_GATE_LOCK_HOLDER="$run" bash "$d/scripts/b.sh" "$1" "$meet" > "$work/pair" 2>&1 & a=$!
    NUC_GATE_LOCK_HOLDER="$run" bash "$d/scripts/b.sh" "$2" "$meet" > "$work/pair2" 2>&1
    wait "$a"
    cat "$work/pair" "$work/pair2" | grep -c MET
  }
  d="$(repo alone)"; new_run
  check "two builds run beside each other" test "$(pair beside beside)" -eq 2
  check "a check that asks to be alone runs beside no build" test "$(pair beside alone)" -eq 0
  check "nor do two of them run beside each other" test "$(pair alone alone)" -eq 0
fi

summary "Build gate self-test"
