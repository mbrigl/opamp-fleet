#!/usr/bin/env bash
#
# Self-test of scripts/check-all.sh, its --changed mode and its output in particular.
#
# Each case runs a copy of this repository's check-all.sh in a throwaway git repository whose
# scripts are stubs: every script the copy runs is replaced by one that prints its own name, so
# the test sees which ran. The self-test stubs declare their inputs in an '# Inputs:' line — a
# file, a directory, a path that does not exist, or no line at all — and the cases change one
# path on a branch and assert which self-tests ran. The checks themselves run in every case.
#
# What scripts/check-rust.sh does is held by its own self-test, scripts/test-check-rust.sh; here
# it is a stub like every other script. Cases hold that a checkout built into a target directory
# outside it, or into its own beside a linked worktree, has its tracked files touched before any
# check starts.
#
# Inputs: scripts/check-all.sh scripts/lib/
#
# Usage:
#     scripts/test-check-all.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
RUNNER="$ROOT/scripts/check-all.sh"

# The cases read no real disk: the guard on free space has cases of its own below. Nor do they
# build into a target directory outside their checkout, which has cases of its own too.
export FLEET_MIN_FREE_GB=0
unset CARGO_TARGET_DIR

# g <dir> <git args...> — git in the fixture with an identity, so that commits need no config.
g() {
  local dir="$1"; shift
  fixture "$dir"
  git -C "$dir" -c user.name=t -c user.email=t@example.invalid "$@"
}

# The scripts the runner runs, in its order, read with the pattern the rule docs/check-lists
# of check-docs.sh uses.
scripts=()
while IFS= read -r line; do
  [[ "$line" =~ ^[[:space:]]*run[[:space:]]+\"[^\"]*\"[[:space:]]+(scripts/[A-Za-z0-9._-]+\.sh) ]] \
    && scripts+=("${BASH_REMATCH[1]}")
done < "$RUNNER"
tests=()
checks=()
for s in "${scripts[@]}"; do
  if [[ "$s" == scripts/test-*.sh ]]; then tests+=("$s"); else checks+=("$s"); fi
done
if ((${#tests[@]} < 4 || ${#checks[@]} < 1)); then
  echo "check-all self-test: the runner lists ${#tests[@]} self-tests and ${#checks[@]} checks; the cases need four and one" >&2
  exit 1
fi
# The four self-tests the cases are about; every other one names a file of its own under src/.
by_file="${tests[0]}" no_line="${tests[1]}" by_dir="${tests[2]}" missing="${tests[3]}"
others="${tests[*]:4}"

# stub <dir> <script> <inputs or empty> — a script that prints its name, with an Inputs line.
stub() {
  {
    printf '#!/usr/bin/env bash\n'
    [[ -n "$3" ]] && printf '# Inputs: %s\n' "$3"
    printf 'echo "RAN %s"\n' "$2"
  } > "$1/$2"
}

# repo <name> — the runner and its stubs committed on main, a branch 'feature' checked out.
# Prints its path.
repo() {
  local dir="$work/$1" s
  mkdir -p "$dir/scripts" "$dir/src" "$dir/lib"
  cp "$RUNNER" "$dir/scripts/check-all.sh"
  mkdir -p "$dir/scripts/lib" && cp "$ROOT/scripts/lib/git.sh" "$ROOT/scripts/lib/bash.sh" "$dir/scripts/lib/"
  for s in "${checks[@]}"; do stub "$dir" "$s" ""; done
  for s in "${tests[@]}"; do
    case "$s" in
      "$by_file") stub "$dir" "$s" "src/by-file.sh" ;;
      "$no_line") stub "$dir" "$s" "" ;;
      "$by_dir") stub "$dir" "$s" "lib/" ;;
      "$missing") stub "$dir" "$s" "src/by-file.sh gone/" ;;
      *) stub "$dir" "$s" "src/$(basename "$s")" ;;
    esac
    : > "$dir/src/$(basename "$s")"
  done
  : > "$dir/src/by-file.sh"
  : > "$dir/lib/x.sh"
  git -C "${dir:?}" init -q -b main
  g "$dir" add -A
  g "$dir" commit -q -m init
  git -C "${dir:?}" switch -q -c feature
  echo "$dir"
}

# expect <name> <dir> <ran> <skipped> [args...] — run the runner with the args; it must exit 0,
# every script of the list <ran> must have run, and none of the list <skipped>.
expect() {
  local name="$1" dir="$2" ran="$3" skipped="$4"
  shift 4
  local out rc s ok=1
  out="$(bash "$dir/scripts/check-all.sh" "$@" 2>&1)"; rc=$?
  ((rc == 0)) || ok=0
  for s in $ran; do [[ "$out" == *"RAN $s"* ]] || ok=0; done
  for s in $skipped; do [[ "$out" != *"RAN $s"* ]] || ok=0; done
  if ((ok)); then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# expect_exit <name> <code> <dir> [args...] — run the runner; it must exit with the code.
expect_exit() {
  local name="$1" want="$2" dir="$3"
  shift 3
  local rc
  bash "$dir/scripts/check-all.sh" "$@" > "$work/out" 2>&1; rc=$?
  if ((rc == want)); then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want, got $rc)" >&2
  sed 's/^/    /' "$work/out" >&2
}

# --- cases ---------------------------------------------------------------------------------

d="$(repo full)"
expect "without --changed everything runs" "$d" "${scripts[*]}" ""

# A green run on a clean tree records the tree for the pre-push hook; a run on a changed tree, and
# a red run, record nothing.
d="$(repo green-tree)"
expect "a green run on a clean tree" "$d" "" "" --changed
tree="$(git -C "$d" rev-parse 'HEAD^{tree}')"
if grep -qxF "$tree" "$d/.git/checks-green-trees" 2>/dev/null; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a green run on a clean tree records its tree for the pre-push hook" >&2
fi
d="$(repo green-tree-dirty)"
echo x > "$d/src/by-file.sh"
expect "a green run on a changed tree" "$d" "" "" --changed
if [[ ! -e "$d/.git/checks-green-trees" ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a green run on a changed tree records no tree" >&2
fi
d="$(repo red-tree)"
printf '#!/usr/bin/env bash\nexit 1\n' > "$d/${checks[0]}"
g "$d" commit -q -am "a red check"
expect_exit "a red run on a clean tree" 1 "$d" --changed
if [[ ! -e "$d/.git/checks-green-trees" ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a red run records no tree" >&2
fi

# The bash floor (NUC-checks-are-bash §1): below it the runner stops before any check and names
# both versions; at it, the guard says nothing.
# Verifies: NUC-checks-are-bash
d="$(repo old-bash)"
out="$(BASH_GUARD_VERSION=3.2 bash "$d/scripts/check-all.sh" 2>&1)"; rc=$?
if ((rc == 2)) && [[ "$out" == *"need bash 4.4 or later"* && "$out" == *"this is bash 3.2"* && "$out" != *"RAN "* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a bash below 4.4 stops the runner before any check (exit $rc)" >&2
fi
out="$(BASH_GUARD_VERSION=4.4 bash "$d/scripts/check-all.sh" 2>&1)"
if [[ "$out" != *"need bash"* && "$out" == *"RAN "* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: bash 4.4 passes the guard silently" >&2
fi

# A disk with less free space than FLEET_MIN_FREE_GB stops the runner before any check, naming
# what is free and where; with enough space the guard says nothing, and a threshold that is no
# number is refused.
# Verifies: NUC-checks-are-bash
d="$(repo short-disk)"
out="$(FLEET_MIN_FREE_GB=20 CHECK_ALL_FREE_GB=7 CARGO_TARGET_DIR="$d/target" \
  bash "$d/scripts/check-all.sh" 2>&1)"; rc=$?
if ((rc == 1)) && [[ "$out" == *"only 7 GB free"* && "$out" == *"$d/target"* && "$out" != *"RAN "* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a short disk stops the runner before any check (exit $rc)" >&2
fi
out="$(FLEET_MIN_FREE_GB=20 CHECK_ALL_FREE_GB=19 bash "$d/scripts/check-all.sh" 2>&1)"; rc=$?
if ((rc == 1)) && [[ "$out" == *"only 19 GB free"* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: one GB below the threshold stops the runner (exit $rc)" >&2
fi
out="$(FLEET_MIN_FREE_GB=20 CHECK_ALL_FREE_GB=20 bash "$d/scripts/check-all.sh" 2>&1)"
if [[ "$out" != *"GB free"* && "$out" == *"RAN "* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: enough space passes the guard silently" >&2
fi
# A leading zero is read in base 10, not as octal.
out="$(FLEET_MIN_FREE_GB=08 CHECK_ALL_FREE_GB=7 bash "$d/scripts/check-all.sh" 2>&1)"; rc=$?
if ((rc == 1)) && [[ "$out" == *"needs 8 GB"* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a threshold of 08 is eight GB (exit $rc)" >&2
fi
# The real free space, read through df: no disk here has a million TB free.
out="$(cd "$d" && FLEET_MIN_FREE_GB=999999999 CARGO_TARGET_DIR=rel/target \
  bash "$d/scripts/check-all.sh" 2>&1)"; rc=$?
if ((rc == 1)) && [[ "$out" == *"GB free on the file system of $d/rel/target"* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: df is read, against an absolute target directory (exit $rc)" >&2
fi
out="$(FLEET_MIN_FREE_GB=lots bash "$d/scripts/check-all.sh" 2>&1)"; rc=$?
if ((rc == 2)) && [[ "$out" == *"FLEET_MIN_FREE_GB must be a number"* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1)); echo "FAIL: a threshold that is no number is refused (exit $rc)" >&2
fi

# A checkout built into a target directory outside it, as a linked worktree into the main
# checkout's, has its tracked files touched before any check starts; a single clone built into its
# own target directory, given or by default, is left as it is. Every stub says whether a tracked
# file is newer than a stamp older than the run, and the files are set to before the stamp first.
d="$(repo touched)"
for s in "${scripts[@]}"; do
  printf 'if [ "%s/src/by-file.sh" -nt "%s/stamp" ]; then echo "SAW NEW"; else echo "SAW OLD"; fi\n' \
    "$d" "$work" >> "$d/$s"
done
g "$d" commit -q -am "stubs that read a file's time"
g "$d" rm -q --cached lib/x.sh
g "$d" commit -q -m "lib/x.sh untracked"
rm "$d/src/$(basename "${tests[0]}")"
# touched <name> <expect NEW or OLD> [env...] — set the tracked files before the stamp, run the
# runner in the checkout with the variables, and hold what every check saw.
touched() {
  local name="$1" want="$2" rc saw
  shift 2
  (cd "$d" && git ls-files -z | xargs -0 touch -c -t 200001010000 --)
  touch -t 200001010000 "$d/lib/x.sh"
  touch -t 200101010000 "$work/stamp"
  out="$(cd "$d" && env -u CARGO_TARGET_DIR "$@" bash scripts/check-all.sh --verbose 2>&1)"; rc=$?
  saw="$(grep -c "^SAW $want$" <<< "$out")"
  check "$name: the runner passes" test "$rc" -eq 0
  check "$name: every check saw the tracked files $([[ "$want" == NEW ]] && echo touched || echo as they were)" \
    test "$saw" -gt 0 -a "$saw" -eq "$(grep -c '^SAW ' <<< "$out")"
  if [[ "$want" == NEW ]]; then
    check "$name: the runner says why it touched them" grep -qE "$why" <<< "$out"
    check "$name: an untracked file is left as it is" test ! "$d/lib/x.sh" -nt "$work/stamp"
    check "$name: a tracked file deleted from the working tree is not made again" \
      test ! -e "$d/src/$(basename "${tests[0]}")"
  else
    check "$name: the runner says nothing of it" test "$(grep -cE "$why" <<< "$out")" -eq 0
  fi
}
why="lies outside the checkout|another worktree of the repository"
# Three runs of the runner, as each costs seconds: the relative path holds that it is read
# against the working directory and that its '..' steps are resolved before the comparison.
touched "a target directory outside the checkout" NEW CARGO_TARGET_DIR="$work/shared/target"
touched "the checkout's own target directory, given" OLD CARGO_TARGET_DIR=../touched/./target
touched "no target directory given" OLD

# The main checkout that builds into its own target directory, beside a linked worktree that may
# build into it too, has its tracked files touched; once the worktree is removed, it is left as it
# is again, as the case before holds of a single clone.
g "$d" worktree add -q "$work/touched-linked" main
touched "the checkout's own target directory, with a linked worktree beside it" NEW
check "a linked worktree: the runner names the other worktree" \
  grep -qF "another worktree of the repository may build into" <<< "$out"
g "$d" worktree remove "$work/touched-linked"

# A target directory that a Cargo configuration sets with build.target-dir, outside the checkout,
# is read as Cargo reads it, through cargo metadata; without cargo the case is skipped.
if command -v cargo > /dev/null 2>&1; then
  printf '[package]\nname = "touched"\nversion = "0.0.0"\nedition = "2021"\n' > "$d/Cargo.toml"
  mkdir -p "$d/.cargo"
  printf '[build]\ntarget-dir = "%s/configured/target"\n' "$work" > "$d/.cargo/config.toml"
  : > "$d/src/lib.rs"
  g "$d" add Cargo.toml .cargo/config.toml src/lib.rs
  g "$d" commit -q -m "a crate whose Cargo configuration sets its target directory"
  touched "a target directory that build.target-dir sets outside the checkout" NEW
  check "build.target-dir: the runner names that target directory" \
    grep -qF "$work/configured/target lies outside the checkout" <<< "$out"
else
  echo "check-all self-test: no cargo here, so the case of build.target-dir is skipped"
fi

d="$(repo untouched)"
expect "--changed on an unchanged branch runs the checks and the self-tests without a line or with a missing input" \
  "$d" "${checks[*]} $no_line $missing" "$by_file $by_dir $others" --changed

d="$(repo file)"
echo change > "$d/src/by-file.sh"
expect "--changed runs a self-test whose input file changed uncommitted" \
  "$d" "$by_file" "$by_dir $others" --changed

d="$(repo committed)"
echo change > "$d/lib/x.sh"
g "$d" commit -q -am change
expect "--changed runs a self-test whose input directory changed in a commit" \
  "$d" "$by_dir" "$by_file $others" --changed

d="$(repo untracked)"
: > "$d/lib/new.sh"
expect "--changed counts an untracked file" "$d" "$by_dir" "$by_file $others" --changed

d="$(repo special-untracked)"
: > "$d/lib/ä.sh"
expect "--changed reads an untracked path with a special character" "$d" "$by_dir" "$by_file $others" --changed

d="$(repo special-committed)"
printf x > "$d/lib/a \"b\".sh"
g "$d" add -A
g "$d" commit -q -m quote
expect "--changed reads a committed path with a quote" "$d" "$by_dir" "$by_file $others" --changed

d="$(repo itself)"
echo "# edited" >> "$d/$by_file"
expect "--changed runs a self-test that itself changed" "$d" "$by_file" "$by_dir $others" --changed

d="$(repo prefix)"
: > "$d/library.sh"
expect "--changed reads a directory input as a directory, not as a prefix" "$d" "" "$by_dir" --changed

d="$(repo origin-main)"
git -C "${d:?}" update-ref refs/remotes/origin/main main
echo change > "$d/lib/x.sh"
g "$d" commit -q -am change
git -C "${d:?}" branch -f main feature
expect "--changed compares with origin/main, not with a local main moved to the branch" \
  "$d" "$by_dir" "$by_file $others" --changed

d="$(repo on-main)"
git -C "${d:?}" switch -q main
expect "--changed on main runs everything" "$d" "${scripts[*]}" "" --changed

# The checks run side by side; their output follows the order of the list, the first check
# finishing last included, and one at a time on CHECK_ALL_JOBS=1.
d="$(repo order)"
echo "sleep 0.5" >> "$d/${scripts[0]}"
want="$(printf 'RAN %s\n' "${scripts[@]}")"
for jobs in "" 1; do
  got="$(CHECK_ALL_JOBS="$jobs" bash "$d/scripts/check-all.sh" 2>&1 | grep -oE 'RAN [^ ]+')"
  check "the output follows the order of the list${jobs:+ on CHECK_ALL_JOBS=$jobs}" \
    test "$got" = "$want"
done

# A passing check shows its last line and what it skipped, a sensor its first line and how many
# more it has, one that fails all it prints, and --verbose everything.
sensor=""
for s in "${checks[@]}"; do [[ "$s" == scripts/sensor-*.sh ]] && { sensor="$s"; break; }; done
d="$(repo output)"
printf 'echo "DETAIL %s"\n' "${tests[0]}" > "$work/detail"
cat "$work/detail" "$d/${tests[0]}" > "$work/stub" && cp "$work/stub" "$d/${tests[0]}"
out="$(bash "$d/scripts/check-all.sh" 2>&1)"
check "a passing check shows its label and its last line" \
  grep -qx "ok: $(grep -m1 -F "${tests[0]}" "$RUNNER" | cut -d'"' -f2) ([0-9][0-9]* s) — RAN ${tests[0]}" <<< "$out"
check "a passing check hides the rest" test "${out/DETAIL/}" = "$out"
out="$(bash "$d/scripts/check-all.sh" --verbose 2>&1)"
check "--verbose shows all a passing check prints" grep -qF "DETAIL ${tests[0]}" <<< "$out"
printf 'echo "DETAIL %s"\nexit 1\n' "${tests[1]}" >> "$d/${tests[1]}"
out="$(bash "$d/scripts/check-all.sh" 2>&1)"
check "a failing check shows all it prints" grep -qF "DETAIL ${tests[1]}" <<< "$out"
check "the runner lists a sensor" test -n "$sensor"
printf 'echo "DETAIL %s"\n' "$sensor" > "$work/detail"
cat "$work/detail" "$d/$sensor" > "$work/stub" && cp "$work/stub" "$d/$sensor"
printf 'echo "ShellCheck skipped"\n' > "$work/detail"
cat "$work/detail" "$d/${tests[2]}" > "$work/stub" && cp "$work/stub" "$d/${tests[2]}"
out="$(bash "$d/scripts/check-all.sh" 2>&1)"
check "a sensor shows its headline and counts the rest" \
  grep -q "sensor: $(grep -m1 -F "$sensor" "$RUNNER" | cut -d'"' -f2) ([0-9][0-9]* s) — DETAIL $sensor (+1 line; --verbose shows them)" <<< "$out"
check "a sensor hides the rest of its report" test "${out/RAN $sensor/}" = "$out"
check "a passing check keeps a line that says it skipped something" \
  grep -qxF "    ShellCheck skipped" <<< "$out"
required="$(grep -m1 -E '^run "[^"]*" scripts/sensor-[^ ]+ --require' "$RUNNER")"
check "a sensor run with --require shows its line as a check does" \
  grep -qx "ok: $(cut -d'"' -f2 <<< "$required") ([0-9][0-9]* s) — RAN $(grep -oE 'scripts/sensor-[^ ]+' <<< "$required")" <<< "$out"
out="$(bash "$d/scripts/check-all.sh" --verbose 2>&1)"
check "--verbose shows a sensor's report in full" grep -qF "RAN $sensor" <<< "$out"

# Each check shows the whole seconds it ran after its label, and the run names the slowest: a
# check that sleeps two seconds shows at least two, and no other is named. A check skipped in
# changed mode shows no time.
d="$(repo times)"
echo "sleep 2" >> "$d/${tests[3]}"
label="$(grep -m1 -F "${tests[3]}" "$RUNNER" | cut -d'"' -f2)"
out="$(bash "$d/scripts/check-all.sh" 2>&1)"
secs="$(sed -n "s/^ok: $label (\([0-9]*\) s) — .*/\1/p" <<< "$out")"
check "a check shows the seconds it ran" test "${secs:-0}" -ge 2
check "every check that ran shows its time" \
  test "$(grep -cE '^(ok|sensor): .* \([0-9]+ s\)' <<< "$out")" -eq "${#scripts[@]}"
check "the run names the slowest check" grep -qx "Slowest: $label, [0-9][0-9]* s; the run took [0-9][0-9]* s." <<< "$out"
out="$(bash "$d/scripts/check-all.sh" --changed 2>&1)"
check "a check skipped in changed mode shows no time" \
  grep -qE "^ok: [^(]* — skipped — neither it nor its inputs changed" <<< "$out"

# at_once <dir> <jobs> [wait] — the most checks the runner had running at once with
# CHECK_ALL_JOBS at jobs: each stub notes a directory of its own while it runs, and how many there
# are. With wait, a stub stays until that many run at once, or 5 s have passed: the stub that
# makes the count notes it as it starts, whatever the load, and only a runner that runs the checks
# one after another waits the bound out. The store steps run alone, so their stub only counts:
# waiting, it would wait the bound out.
at_once() {
  local s want="${3:-0}" bound
  mkdir -p "$1/running"
  for s in "${scripts[@]}"; do
    bound=100
    [[ "$s" == scripts/check-store.sh ]] && bound=0
    # shellcheck disable=SC2016 # the stub's variables, not this script's
    printf 'mkdir "%s/running/$$"; ls "%s/running" | wc -l >> "%s/counts"; i=0; while [ "$(ls "%s/running" | wc -l)" -lt %s ] && [ $i -lt %s ]; do sleep 0.05; i=$((i + 1)); done; sleep 0.1; rmdir "%s/running/$$"\n' \
      "$1" "$1" "$1" "$1" "$want" "$bound" "$1" >> "$1/$s"
  done
  : > "$1/counts"
  CHECK_ALL_JOBS="$2" bash "$1/scripts/check-all.sh" > /dev/null 2>&1
  sort -n "$1/counts" | tail -n 1 | tr -d ' '
}

d="$(repo capped)"
check "CHECK_ALL_JOBS=2 runs no more than two checks at once" test "$(at_once "$d" 2)" -le 2
d="$(repo uncapped)"
check "the checks run side by side" test "$(at_once "$d" "${#scripts[@]}" 3)" -gt 2

# The two store steps start only once every other check has ended, and one after the other, in
# --changed mode with its skipped self-tests too. Every other stub holds a marker while it runs,
# until a store step has run or 0.5 s has passed. A store stub holds a marker of its own, waits
# until it sees another marker or 0.5 s has passed, and notes how many of either it saw. A runner
# that starts a store step beside another check lets it see that check's marker, whatever the
# load; only a runner that keeps them apart waits the bound out.
stores_last() {
  local s
  mkdir -p "$1/busy" "$1/store"
  for s in "${scripts[@]}"; do
    [[ "$s" == scripts/check-store.sh ]] && continue
    # shellcheck disable=SC2016 # the stub's variables, not this script's
    printf 'mkdir "%s/busy/$$"; i=0; while [ ! -e "%s/stored" ] && [ $i -lt 10 ]; do sleep 0.05; i=$((i + 1)); done; rmdir "%s/busy/$$"\n' \
      "$1" "$1" "$1" >> "$1/$s"
  done
  # shellcheck disable=SC2016 # the stub's variables, not this script's
  printf 'mkdir "%s/store/$1"; i=0; while [ "$(ls "%s/busy" | wc -l)" -eq 0 ] && [ "$(ls "%s/store" | wc -l)" -lt 2 ] && [ $i -lt 10 ]; do sleep 0.05; i=$((i + 1)); done; echo "$1 $(ls "%s/busy" | wc -l) $(($(ls "%s/store" | wc -l) - 1))" >> "%s/seen"; touch "%s/stored"; rmdir "%s/store/$1"\n' \
    "$1" "$1" "$1" "$1" "$1" "$1" "$1" "$1" >> "$1/scripts/check-store.sh"
  # The stubs committed and main moved to them, so --changed skips the self-tests it would skip.
  g "$1" commit -q -am stubs
  git -C "${1:?}" branch -f main feature
}
check "the runner lists the two store steps" \
  test "$(printf '%s\n' "${scripts[@]}" | grep -cxF scripts/check-store.sh)" -eq 2
for mode in "" --changed; do
  d="$(repo "stores-last$mode")"
  stores_last "$d"
  CHECK_ALL_JOBS="${#scripts[@]}" bash "$d/scripts/check-all.sh" $mode > "$work/out" 2>&1; rc=$?
  # One line a store step: the store, the other checks running, the other store steps running.
  got="$rc $(tr '\n' ' ' < "$d/seen" 2>/dev/null)"
  check "the store steps start once every other check has ended, one after the other${mode:+, with $mode}" \
    test "$got" = "0 s3 0 0 postgres 0 0 "
  [[ "$got" == "0 s3 0 0 postgres 0 0 " ]] || echo "    exit and seen: $got" >&2
  if [[ -n "$mode" ]]; then
    check "with --changed a self-test was skipped there" grep -qF "skipped — neither it" "$work/out"
  fi
done

d="$(repo jobs-zero)"
CHECK_ALL_JOBS=0 expect_exit "CHECK_ALL_JOBS=0 exits 2" 2 "$d"

# A runner stopped by TERM stops the checks it started and waits for them: none finishes after
# it, and one that cleans up on TERM has done so when the runner returns. The runner is stopped
# once the check that cleans up has set its trap, and the checks finish only once they are let
# go after it returned, so how fast they start decides nothing.
d="$(repo stopped)"
# shellcheck disable=SC2016 # the stub's variable, not this script's
printf 'trap '\''sleep 0.3; touch "%s/cleaned"; exit 1'\'' TERM; touch "%s/armed"; sleep 60 & wait $!\n' \
  "$d" "$d" >> "$d/${scripts[0]}"
for s in "${scripts[@]}"; do
  printf 'touch "%s/started"; while [ ! -e "%s/go" ]; do sleep 0.05; done; touch "%s/finished"\n' \
    "$d" "$d" "$d" >> "$d/$s"
done
bash "$d/scripts/check-all.sh" > /dev/null 2>&1 &
runner=$!
for _ in $(seq 100); do [[ -e "$d/armed" && -e "$d/started" ]] && break; sleep 0.1; done
check "the check that cleans up set its trap" test -e "$d/armed"
kill -TERM "$runner"
# A runner that does not stop its checks would wait on them while they wait on go: the watchdog
# ends that after 10 s, and the case fails on it rather than hanging.
( sleep 10; touch "$d/watchdog" "$d/go"; kill -KILL "$runner" 2>/dev/null ) &
watchdog=$!
wait "$runner"; rc=$?
kill "$watchdog" 2>/dev/null
wait "$watchdog" 2>/dev/null
touch "$d/go"
check "a runner stopped by TERM returns before the watchdog fires" test ! -e "$d/watchdog"
check "a runner stopped by TERM exits 143" test "$rc" -eq 143
check "and had started a check" test -e "$d/started"
check "and returns once a check that cleans up on TERM has done so" test -e "$d/cleaned"
sleep 1.2
check "and no check it started finishes after it" test ! -e "$d/finished"

d="$(repo unknown)"
expect_exit "an unknown argument exits 2" 2 "$d" --everything

d="$(repo red)"
printf 'exit 1\n' >> "$d/${checks[0]}"
expect_exit "--changed fails on a red check" 1 "$d" --changed

# --- summary -------------------------------------------------------------------------------

summary "check-all self-test"
