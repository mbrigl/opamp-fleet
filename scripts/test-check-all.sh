#!/usr/bin/env bash
#
# Self-test of scripts/check-all.sh, its --changed mode and its output in particular.
#
# Each case runs a copy of this repository's check-all.sh in a throwaway git repository whose
# scripts are stubs: every script the copy runs is replaced by one that prints its own name, and
# the arguments it was given where it was given any, so the test sees which ran and with what.
# The self-test stubs declare their inputs in an '# Inputs:' line — a file, a directory, a path
# that does not exist, or no line at all — and the cases change one path on a branch and assert
# which self-tests ran. The checks themselves run in every case.
# A host subdirectory of stubs, and one with the headers of the template's own host scripts, show
# which of its scripts the runner finds. The inputs leave scripts/host/ out: a project without the
# adapter has none, and an input that does not exist runs this self-test on every --changed run.
# A change of a host script, its header or its name, reruns it in CI, which runs every self-test
# of a pull request that changes a path under scripts/.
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
# The copies the cases run take a lock under $work, never the one of a run of this machine.
export CHECK_ALL_LOCK="$work/run.lock"
# In CI the runner skips the checks that build the product, which has a case of its own below.
unset CI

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

# stub <dir> <script> <inputs or empty> — a script that prints the arguments it was given, where
# it was given any, and then its name, with an Inputs line.
stub() {
  {
    printf '#!/usr/bin/env bash\n'
    [[ -n "$3" ]] && printf '# Inputs: %s\n' "$3"
    # shellcheck disable=SC2016 # the stub's arguments, not this script's
    printf '(($#)) && echo "ARGS %s: $*"\n' "$2"
    printf 'echo "RAN %s"\n' "$2"
  } > "$1/$2"
}

# repo <name> — the runner and its stubs committed on main, a branch 'feature' checked out.
# Prints its path.
repo() {
  local dir="$work/$1" s
  mkdir -p "$dir/scripts" "$dir/src" "$dir/lib"
  cp "$RUNNER" "$dir/scripts/check-all.sh"
  mkdir -p "$dir/scripts/lib" && cp "$ROOT/scripts/lib/git.sh" "$ROOT/scripts/lib/bash.sh" "$ROOT/scripts/lib/host.sh" "$dir/scripts/lib/"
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

# Discovery (NUC-host-is-an-adapter §3): the runner runs each self-test, check, and sensor of a
# subdirectory of scripts/host/, but a sensor whose header says it runs on instruction and a
# script of no such kind, and it names no host. A host's sensor reports as a sensor does, and a
# host's self-test runs in changed mode only where its inputs changed. Without the directory the
# runner runs none of them and is green.
# Verifies: NUC-host-is-an-adapter
host="scripts/host/acme"
host_ran="$host/test-acme.sh $host/check-acme.sh $host/sensor-acme.sh"
d="$(repo host)"
mkdir -p "$d/$host"
for s in $host_ran; do stub "$d" "$s" "src/by-file.sh"; done
printf '#!/usr/bin/env bash\n#\n# Sensor: acme.\n#\n# On instruction: it reads the host.\n\necho "RAN %s"\n' \
  "$host/sensor-acme-by-hand.sh" > "$d/$host/sensor-acme-by-hand.sh"
printf '#!/usr/bin/env bash\necho "RAN %s"\n' "$host/helper.sh" > "$d/$host/helper.sh"
g "$d" add -A
g "$d" commit -q -m host
git -C "${d:?}" branch -f main feature
expect "the runner runs a host subdirectory's self-test, check, and sensor" \
  "$d" "$host_ran" "$host/sensor-acme-by-hand.sh $host/helper.sh"
out="$(bash "$d/scripts/check-all.sh" 2>&1)"
check "a host's sensor shows as a sensor" \
  grep -q "^sensor: .*sensor-acme.sh ([0-9][0-9]* s) — RAN $host/sensor-acme.sh" <<< "$out"
check "the runner names no host subdirectory" test -z "$(grep -E 'acme|scripts/host/[A-Za-z0-9]' "$RUNNER")"
expect "--changed skips a host self-test whose inputs did not change" \
  "$d" "$host/check-acme.sh $host/sensor-acme.sh" "$host/test-acme.sh" --changed
echo change > "$d/src/by-file.sh"
expect "--changed runs a host self-test whose input changed" "$d" "$host/test-acme.sh" "" --changed
rm -rf "${d:?}/scripts/host"
expect "without a host directory the runner runs none of its scripts and is green" \
  "$d" "" "$host_ran $host/sensor-acme-by-hand.sh"

# The template's GitHub adapter: the repository-settings self-test runs from its subdirectory,
# and the sensor, on instruction by its header, does not. Each script of the template's host
# directories stands in the fixture with its header as it is. A project that removed the adapter
# (NUC-host-is-an-adapter §6) has nothing here to hold.
if [[ -d "$ROOT/scripts/host/github" ]]; then
  d="$(repo template-host)"
  for f in "$ROOT"/scripts/host/*/*.sh; do
    [[ -f "$f" ]] || continue
    rel="${f#"$ROOT"/}"
    mkdir -p "$d/${rel%/*}"
    { awk '!/^#/ { exit } { print }' "$f"; printf 'echo "RAN %s"\n' "$rel"; } > "$d/$rel"
  done
  expect "the template's repository-settings self-test runs from the GitHub subdirectory, and the sensor does not" \
    "$d" "scripts/host/github/test-sensor-repo-settings.sh" "scripts/host/github/sensor-repo-settings.sh"
fi

# The CI option (NUC-host-is-an-adapter §4): '--ci <target> <base> <head>' hands the pull
# request's range to each script that reads one, in the form that script takes, and no other
# script gets an argument. An empty target is no pull request, as on a push or the weekly run:
# the runner reads as it does without the option. The option wants its three values.
# Verifies: NUC-host-is-an-adapter
declare -A ranged=(
  [scripts/sensor-tests-kept.sh]="B0"
  [scripts/sensor-binding-adrs.sh]="B0"
  [scripts/sensor-plain-rules.sh]="--require B0"
  [scripts/sensor-review-binding.sh]="B0 H0"
  [scripts/check-fixups.sh]="T0 B0 H0"
)
# template_args — the ARGS lines on stdin of the scripts above.
template_args() { local IFS='|'; grep -E "^ARGS (${!ranged[*]}): "; }
d="$(repo ci)"
out="$(bash "$d/scripts/check-all.sh" --ci T0 B0 H0 --verbose 2>&1)"; rc=$?
check "--ci passes" test "$rc" -eq 0
for s in "${!ranged[@]}"; do
  check "--ci hands $s '${ranged[$s]}'" grep -qxF "ARGS $s: ${ranged[$s]}" <<< "$out"
done
# A line of this project's may carry arguments of its own, and the scripts that take the base beside
# the template's are these.
own_ranged='scripts/(sensor-(timed-waits|implements-adrs|changelog)|check-(comment-width|moved-paths))\.sh'
check "--ci hands no other script the range" \
  test "$(grep -E '^ARGS .* (T0|B0|H0)( |$)' <<< "$out" | grep -cvE "^ARGS $own_ranged: ")" -eq "${#ranged[@]}"
out="$(bash "$d/scripts/check-all.sh" --verbose 2>&1)"
check "without --ci only the plain rules get an argument, --require" \
  test "$(template_args <<< "$out")" = "ARGS scripts/sensor-plain-rules.sh: --require"
out="$(bash "$d/scripts/check-all.sh" --ci "" "" "" --verbose 2>&1)"
check "--ci with an empty target reads as without it" \
  test "$(template_args <<< "$out")" = "ARGS scripts/sensor-plain-rules.sh: --require"
expect_exit "--ci without its three values exits 2" 2 "$d" --ci T0 B0
expect "--ci with a base that names no commit runs everything" "$d" "${scripts[*]}" "" --ci T0 B0 H0 --verbose
out="$(bash "$d/scripts/check-all.sh" --ci T0 B0 H0 2>&1)"
check "--ci with a base that names no commit says that every self-test runs" \
  grep -qF "check-all: the base 'B0' names no commit here, so every self-test runs" <<< "$out"

# On a pull request a self-test runs by the paths the pull request changes, from its merge base
# with the target to the head; one that changes a path under scripts/, .agents/skills/, or
# .githooks/ runs every self-test, and so does a run that names no pull request.
# Verifies: NUC-checks-are-bash
d="$(repo ci-untouched)"
: > "$d/README.md"
g "$d" add -A
g "$d" commit -q -m docs
expect "a pull request that changes no input runs the checks and the self-tests without a line or with a missing input" \
  "$d" "${checks[*]} $no_line $missing" "$by_file $by_dir $others" --ci main main H0 --verbose
out="$(bash "$d/scripts/check-all.sh" --ci main main H0 2>&1)"
check "a self-test skipped on a pull request says that the run on main runs it" \
  grep -qE "skipped — neither it nor its inputs changed in the pull request; the run on main runs it" <<< "$out"
expect "a run that names no pull request runs everything" "$d" "${scripts[*]}" "" --ci "" "" "" --verbose

d="$(repo ci-input)"
echo change > "$d/lib/x.sh"
g "$d" commit -q -am change
expect "a pull request runs a self-test whose input it changes" \
  "$d" "$by_dir" "$by_file $others" --ci main main H0 --verbose
echo change > "$d/src/by-file.sh"
expect "a pull request counts no change left uncommitted" \
  "$d" "$by_dir" "$by_file $others" --ci main main H0 --verbose

d="$(repo ci-target-moved)"
git -C "${d:?}" switch -q main
echo change > "$d/lib/x.sh"
g "$d" commit -q -am "the target moves"
git -C "${d:?}" switch -q feature
: > "$d/README.md"
g "$d" add -A
g "$d" commit -q -m docs
expect "a pull request counts no change the target made after the merge base" \
  "$d" "" "$by_file $by_dir $others" --ci main main H0 --verbose
# CI checks out the merge of the head into the target, and may name a base older than the target
# it merged: the first parent of the merge is the target, so its later change does not count.
old="$(git -C "$d" merge-base main feature)"
head="$(git -C "$d" rev-parse feature)"
git -C "${d:?}" switch -q --detach main
g "$d" merge -q --no-ff -m "the merge CI checks out" feature
expect "a pull request checked out as its merge counts no change of the target, with a base that lags it" \
  "$d" "" "$by_file $by_dir $others" --ci main "$old" "$head" --verbose

d="$(repo ci-quote)"
printf x > "$d/lib/a \"b\".sh"
g "$d" add -A
g "$d" commit -q -m quote
expect "a pull request reads a changed path with a quote" "$d" "$by_dir" "$by_file $others" --ci main main H0 --verbose
expect "--changed beside --ci reads the pull request" "$d" "$by_dir" "$by_file $others" --changed --ci main main H0 --verbose

d="$(repo ci-deleted)"
g "$d" rm -q src/by-file.sh
g "$d" commit -q -m "an input goes"
expect "a pull request that deletes an input runs its self-test" "$d" "$by_file" "$by_dir $others" --ci main main H0 --verbose

for path in scripts/new.sh .agents/skills/x/SKILL.md .githooks/pre-push; do
  d="$(repo "ci-all-$(basename "$path")")"
  mkdir -p "$d/$(dirname "$path")"
  : > "$d/$path"
  g "$d" add -A
  g "$d" commit -q -m "$path"
  expect "a pull request that changes $path runs every self-test" "$d" "${scripts[*]}" "" --ci main main H0 --verbose
done

# A self-test whose header says it repeats the others runs by its inputs there too.
d="$(repo ci-repeats)"
git -C "${d:?}" switch -q main
echo "# Repeats the others: each of the rest" >> "$d/$by_dir"
g "$d" commit -q -am "a self-test that repeats the others"
git -C "${d:?}" switch -q -C feature
: > "$d/scripts/new.sh"
g "$d" add -A
g "$d" commit -q -m "a script"
expect "a pull request that changes a script leaves out the self-test that repeats the others" \
  "$d" "${checks[*]} $by_file $no_line $missing $others" "$by_dir" --ci main main H0 --verbose
echo change > "$d/lib/x.sh"
g "$d" commit -q -am "its input"
expect "a pull request that changes a script and its input runs it" \
  "$d" "${scripts[*]}" "" --ci main main H0 --verbose
expect "a run that names no pull request runs it" "$d" "${scripts[*]}" "" --ci "" "" "" --verbose

# The checks run side by side; their output follows the order of the list, the first check
# finishing last included, and one at a time on CHECK_ALL_JOBS=1,
# and on CHECK_ALL_JOBS=2, where blocks are shown while the runner still starts checks.
d="$(repo order)"
echo "sleep 0.5" >> "$d/${scripts[0]}"
want="$(printf 'RAN %s\n' "${scripts[@]}")"
for jobs in "" 1 2; do
  got="$(CHECK_ALL_JOBS="$jobs" bash "$d/scripts/check-all.sh" 2>&1 | grep -oE 'RAN [^ ]+')"
  check "the output follows the order of the list${jobs:+ on CHECK_ALL_JOBS=$jobs}" \
    test "$got" = "$want"
done

# A check's block stands in the output as soon as it and every check before it have ended, not
# once the slowest has (hivevm/nuc#115). The second check fails at once; the last waits for a file
# the case writes once it reads the second check's block in the runner's output, or after five
# seconds, and gives up after ten seconds with a word of its own. With two checks at once the
# block is printed while the runner still starts checks, with one at a time between them, and
# with a job for every check after the last has started.
early() {
  local d="$1" jobs="$2" runner seen=0
  printf 'echo "EARLY %s"\nexit 1\n' "${scripts[1]}" >> "$d/${scripts[1]}"
  # shellcheck disable=SC2016 # the stub's loop, not this script's
  printf 'for _ in $(seq 100); do [[ -e "%s/release" ]] && exit 0; sleep 0.1; done; echo "GAVE UP"\n' \
    "$d" >> "$d/${scripts[-1]}"
  CHECK_ALL_JOBS="$jobs" bash "$d/scripts/check-all.sh" > "$d/out" 2>&1 &
  runner=$!
  for _ in $(seq 50); do
    grep -qF "EARLY ${scripts[1]}" "$d/out" 2>/dev/null && { seen=1; break; }
    sleep 0.1
  done
  touch "$d/release"
  wait "$runner"
  check "a check that fails at once is shown before the last check ends (CHECK_ALL_JOBS=$jobs)" \
    test "$seen" -eq 1
  check "the last check ran to its end (CHECK_ALL_JOBS=$jobs)" test -z "$(grep -F 'GAVE UP' "$d/out")"
}
for jobs in 2 1 $((${#scripts[@]} + 1)); do early "$(repo "early-$jobs")" "$jobs"; done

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

# at_once <dir> <jobs> — the most checks the runner had running at once with CHECK_ALL_JOBS at
# jobs: each stub notes a directory of its own while it runs, and how many there are.
at_once() {
  local s
  mkdir -p "$1/running"
  for s in "${scripts[@]}"; do
    # shellcheck disable=SC2016 # the stub's variables, not this script's
    printf 'mkdir "%s/running/$$"; ls "%s/running" | wc -l >> "%s/counts"; sleep 0.1; rmdir "%s/running/$$"\n' \
      "$1" "$1" "$1" "$1" >> "$1/$s"
  done
  : > "$1/counts"
  CHECK_ALL_JOBS="$2" bash "$1/scripts/check-all.sh" > /dev/null 2>&1
  sort -n "$1/counts" | tail -n 1 | tr -d ' '
}

d="$(repo capped)"
check "CHECK_ALL_JOBS=2 runs no more than two checks at once" test "$(at_once "$d" 2)" -le 2
d="$(repo uncapped)"
check "the checks run side by side" test "$(at_once "$d" "${#scripts[@]}")" -gt 2

d="$(repo jobs-zero)"
CHECK_ALL_JOBS=0 expect_exit "CHECK_ALL_JOBS=0 exits 2" 2 "$d"

# stopped <name> <dir> — a runner stopped by TERM stops the checks it started and waits for them:
# none outlives it, and one that cleans up on TERM has done so when the runner returns. Each check
# notes its process id first and then sleeps far longer than the case runs, so a check left
# running is found alive, however long a loaded machine takes to pass the TERM on, and a runner
# that waited for them instead of stopping them would take a minute. A second after the runner
# returns, a check it orphaned has noted its id too. Only the first check, the one that cleans up,
# notes its start, once its trap stands, so the TERM never finds it without the trap.
stopped() {
  local name="$1" d="$2" s runner rc took started_at pid
  local -a alive=()
  # shellcheck disable=SC2016 # the stub's variables, not this script's
  printf 'echo $$ >> "%s/pids"; trap '\''kill $!; sleep 0.3; touch "%s/cleaned"; exit 1'\'' TERM; touch "%s/started"; sleep 60 & wait $!\n' \
    "$d" "$d" "$d" >> "$d/${scripts[0]}"
  for s in "${scripts[@]:1}"; do
    # shellcheck disable=SC2016 # the stub's variable, not this script's
    printf 'echo $$ >> "%s/pids"; exec sleep 60\n' "$d" >> "$d/$s"
  done
  started_at=$SECONDS
  bash "$d/scripts/check-all.sh" > /dev/null 2>&1 &
  runner=$!
  for _ in $(seq 100); do [[ -e "$d/started" ]] && break; sleep 0.1; done
  kill -TERM "$runner"
  wait "$runner"; rc=$? took=$((SECONDS - started_at))
  sleep 1
  while read -r pid; do kill -0 "$pid" 2>/dev/null && alive+=("$pid"); done < <(cat "$d/pids" 2>/dev/null)
  ((${#alive[@]})) && kill "${alive[@]}" 2>/dev/null
  check "$name exits 143" test "$rc" -eq 143
  check "$name had started a check" test -e "$d/started"
  check "$name returns once a check that cleans up on TERM has done so" test -e "$d/cleaned"
  check "$name: no check it started outlives it" test "${#alive[@]}" -eq 0
  check "$name stops its checks rather than waiting for them to end" test "$took" -lt 30
}
stopped "a runner stopped by TERM" "$(repo stopped)"

# A TERM that reaches a job after it started its check and before it holds the check's id is not
# lost. A copy of the runner sleeps a second at that point of each job, so the TERM lands there.
d="$(repo stopped-early)"
sed 's|^    bash "\$ROOT/\$script" "\$@" > "\$out/\$i" 2>&1 &$|&\n    sleep 1|' "$RUNNER" > "$d/scripts/check-all.sh"
check "a copy of the runner waits between starting a check and taking its id" \
  test "$(grep -c '^    sleep 1$' "$d/scripts/check-all.sh")" -eq "$(($(grep -c '^    sleep 1$' "$RUNNER") + 1))"
stopped "a runner stopped by TERM before a job holds its check's id" "$d"

# A runner stopped while checks still run keeps the blocks it showed and shows nothing more: the
# first check ends at once, every other sleeps, and the TERM comes once its block stands.
d="$(repo stopped-shown)"
for s in "${scripts[@]:1}"; do
  # shellcheck disable=SC2016 # the stub's variable, not this script's
  printf 'echo $$ >> "%s/pids"; exec sleep 60\n' "$d" >> "$d/$s"
done
bash "$d/scripts/check-all.sh" > "$d/out" 2>&1 &
runner=$!
shown=0
for _ in $(seq 100); do grep -qF "RAN ${scripts[0]}" "$d/out" && { shown=1; break; }; sleep 0.1; done
kill -TERM "$runner"
wait "$runner"
while read -r pid; do kill "$pid" 2>/dev/null; done < <(cat "$d/pids" 2>/dev/null)
check "a stopped runner had shown the block of the check that ended" test "$shown" -eq 1
check "a stopped runner keeps that block" grep -qF "RAN ${scripts[0]}" "$d/out"
check "a stopped runner shows no block of a check that had not ended" \
  test -z "$(grep -F "RAN ${scripts[1]}" "$d/out")"
check "a stopped runner names no slowest check and no result" \
  test -z "$(grep -E '^(Slowest:|All checks passed|FAILED:)' "$d/out")"

d="$(repo unknown)"
expect_exit "an unknown argument exits 2" 2 "$d" --everything

d="$(repo red)"
printf 'exit 1\n' >> "$d/${checks[0]}"
expect_exit "--changed fails on a red check" 1 "$d" --changed

# One run at a time: a run takes the lock and removes it when it ends; a second run waits while a
# live run holds it and says so; a lock whose run has ended is taken over; a run beneath the one
# that holds the lock takes none. Each case names a lock of its own, and none inherits the holder
# of a check-all.sh that runs this self-test.
# locked <lock> <dir> [env...] — run the runner on the lock without an inherited holder.
locked() {
  local lock="$1" dir="$2"
  shift 2
  env -u CHECK_ALL_LOCK_HOLDER CHECK_ALL_LOCK="$lock" "$@" bash "$dir/scripts/check-all.sh" 2>&1
}
d="$(repo lock)"
# shellcheck disable=SC2016 # expanded by the stub when it runs
echo 'echo "HOLDER ${CHECK_ALL_LOCK_HOLDER:-none}"' >> "$d/${checks[0]}"
out="$(locked "$work/lock-free" "$d")"; rc=$?
check "a run takes a free lock and passes" test "$rc" -eq 0
check "and hands its checks its own process id as the holder" grep -qE "HOLDER [0-9]+" <<< "$out"
check "and removes the lock when it ends" test ! -e "$work/lock-free"
# The holder releases its lock as a run does when it ends: it removes the directory.
mkdir "$work/lock-held"
(sleep 2; rm -rf "$work/lock-held") & holder=$!
echo "$holder" > "$work/lock-held/pid"
start=$SECONDS
out="$(locked "$work/lock-held" "$d")"; rc=$?
check "a run waits while a live run holds the lock, and then passes" \
  test "$rc" -eq 0 -a $((SECONDS - start)) -ge 1
check "and says that it waits, naming the run and the lock" \
  grep -qF "waits for run $holder to end, which holds the lock $work/lock-held" <<< "$out"
check "and takes the lock its holder released, not over it" \
  test -z "$(grep -F 'takes over' <<< "$out")" -a ! -e "$work/lock-held"
wait "$holder"
true & ended=$!
wait "$ended"
mkdir "$work/lock-stale" && echo "$ended" > "$work/lock-stale/pid"
out="$(locked "$work/lock-stale" "$d")"; rc=$?
check "a run takes over a lock whose run has ended, says so, and passes" \
  test "$rc" -eq 0 -a -n "$(grep -F "takes over the lock $work/lock-stale of run $ended" <<< "$out")"
# The run beneath says by its output that it did not wait, never by the clock, which a loaded
# runner stretches. Its holder lives a few seconds: a run that waited wrongly would say so and then
# take the lock over, rather than wait for the self-test itself.
sleep 3 & holder=$!
mkdir "$work/lock-own" && echo "$holder" > "$work/lock-own/pid"
out="$(locked "$work/lock-own" "$d" CHECK_ALL_LOCK_HOLDER=$holder)"; rc=$?
check "a run beneath the holder neither waits nor removes the lock" \
  test "$rc" -eq 0 -a -z "$(grep -F -e "waits for run" -e "takes over" <<< "$out")" -a -e "$work/lock-own/pid"
kill "$holder" 2>/dev/null; wait "$holder" 2>/dev/null

# --- what this project adds to the runner --------------------------------------------------

# A green run on a clean tree records the tree for the pre-push hook; a run on a changed tree, and
# a red run, record nothing.
# recorded <dir> — whether the tree of HEAD stands in the record.
# shellcheck disable=SC2317,SC2329 # run by check
recorded() { grep -qxF "$(git -C "$1" rev-parse 'HEAD^{tree}')" "$1/.git/checks-green-trees" 2>/dev/null; }
d="$(repo green-tree)"
expect "a green run on a clean tree" "$d" "" "" --changed
check "a green run on a clean tree records its tree" recorded "$d"
d="$(repo green-tree-dirty)"
echo x > "$d/src/by-file.sh"
expect "a green run on a changed tree" "$d" "" "" --changed
check "a green run on a changed tree records nothing" test ! -e "$d/.git/checks-green-trees"
d="$(repo red-tree)"
printf '#!/usr/bin/env bash\nexit 1\n' > "$d/${checks[0]}"
g "$d" commit -q -am "a red check"
expect_exit "a red run on a clean tree" 1 "$d" --changed
check "a red run records nothing" test ! -e "$d/.git/checks-green-trees"

# --only runs the one check with that label, hands it what follows, exits as it does, and records
# no tree; a label the list does not hold is refused.
# Verifies: NUC-host-is-an-adapter
d="$(repo only)"
out="$(bash "$d/scripts/check-all.sh" --only "S3 store" --resolve x 2>&1)"; rc=$?
check "--only passes the line's arguments and those that follow" \
  grep -qxF "ARGS scripts/check-store.sh: s3 --resolve x" <<< "$out"
check "--only runs that check alone" test "$rc" -eq 0 -a "$(grep -c '^RAN ' <<< "$out")" -eq 1
check "--only records no tree" test ! -e "$d/.git/checks-green-trees"
expect_exit "--only with a label the list does not hold" 2 "$d" --only "No such check"
expect_exit "--only without a label" 2 "$d" --only
printf '#!/usr/bin/env bash\nexit 7\n' > "$d/scripts/check-store.sh"
expect_exit "--only exits as the check does" 7 "$d" --only "S3 store"

# A line passes --changed in changed mode only, and --only runs the check whole.
check "without --changed a line passes none" \
  test -z "$(bash "$d/scripts/check-all.sh" --only "Build, test and lint" 2>&1 | grep -F -- --changed)"

# In CI the checks that build the product run by --only in jobs of their own, so the job that runs
# the list skips them and says so.
d="$(repo in-ci)"
out="$(CI=true bash "$d/scripts/check-all.sh" 2>&1)"
check "in CI the list skips a check that builds the product" \
  test -z "$(grep -F "RAN scripts/check-rust.sh" <<< "$out")"
check "and says that a job of its own runs it" grep -qF "a job of its own runs it in CI" <<< "$out"
check "and runs the others" grep -qF "RAN scripts/check-docs.sh" <<< "$out"
out="$(CI=true bash "$d/scripts/check-all.sh" --only "Build, test and lint" 2>&1)"
check "in CI --only runs it" grep -qF "RAN scripts/check-rust.sh" <<< "$out"

# --- summary -------------------------------------------------------------------------------

summary "check-all self-test"
