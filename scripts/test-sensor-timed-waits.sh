#!/usr/bin/env bash
#
# Self-test of scripts/sensor-timed-waits.sh.
#
# Verifies: NUC-checks-are-bash
# Verifies: DEV-tests-nextest-events-chromium
#
# Each case builds a throwaway git repository under a temporary directory with a base commit,
# applies a change as a later commit, runs the sensor against the pair, and asserts the exit code
# and the line a reader would meet (docs/CONVENTIONS.md, "A test waits for its event, never for a
# time"): a sleep or a Duration literal added to a Rust test without a reason is listed; one with
# its reason, a wait through the waiter or under a timeout, and the same lines outside the tests,
# are not. The cases stood in scripts/test-sensor-tests-kept.sh while the section was part of
# that sensor. A move git sees as no rename carries its waits unread; a wait whose text changed is
# read. Then the cases of '--require': a sleep without its reason fails and is named, a
# Duration literal is listed and passes, and what no change adds passes. Last, base and head the
# same commit, the two lines of scripts/check-all.sh that run the sensor, and the step of
# .github/workflows/checks.yml that passes '--require'.
#
# Inputs: scripts/sensor-timed-waits.sh scripts/lib/ scripts/check-all.sh .github/workflows/checks.yml
#
# Usage:
#     scripts/test-sensor-timed-waits.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SENSOR="$ROOT/scripts/sensor-timed-waits.sh"

# commit <dir> <message> — stage everything and commit with a fixed identity.
commit() {
  fixture "$1"
  git -C "${1:?}" add -A
  git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q -m "$2"
}

# repo <name> — a repository whose base commit, a README, is tagged 'base', printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  printf '# Fixture\n' > "$dir/README.md"
  commit "$dir" "base"
  git -C "${dir:?}" tag base
  echo "$dir"
}

# expect <exit code> <name> <dir> <needle> [base] — run the sensor in the repository against the
# given base (default 'base'), with the flags of $flag; the output must contain the needle.
flag=()
expect() {
  local want="$1" name="$2" dir="$3" needle="$4" base="${5-base}"
  local out rc
  fixture "$dir"
  out="$(bash "$SENSOR" --root "$dir" ${flag[@]+"${flag[@]}"} "$base" 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# --- cases -----------------------------------------------------------------------------------

d="$(repo timed-sleep-in-a-test)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    std::thread::sleep(std::time::Duration::from_millis(500));\n}\n' > "$d/crates/x/tests/a.rs"
commit "$d" "a test that sleeps"
expect 0 "a thread::sleep( added to a test without a reason is listed, with file and line" "$d" \
  "timed wait added: crates/x/tests/a.rs:2:     std::thread::sleep("
expect 0 "a sleep is one finding" "$d" "1 timed wait(s)"

d="$(repo timed-waits-with-their-reason)"
mkdir -p "$d/crates/x/tests"
cat > "$d/crates/x/tests/a.rs" <<'RS'
async fn a() {
    std::thread::sleep(Duration::from_millis(5)); // timed: the race this test provokes
    common::wait_until("the agent", || state.agent()).await;
    common::wait_until_within(Duration::from_secs(60), "the restart", || state.up()).await;
    tokio::time::timeout(Duration::from_secs(10), session.next()).await;
    assert_eq!(backoff.next(), Duration::from_secs(1));
}
RS
commit "$d" "waits with a reason, through the waiter, under a timeout"
expect 0 "a wait with its reason, through the waiter, under a timeout or in an assertion is not listed" "$d" \
  "nothing to report"

d="$(repo timed-every-form)"
mkdir -p "$d/crates/x/tests"
cat > "$d/crates/x/tests/a.rs" <<'RS'
async fn a() {
    tokio::time::sleep(step).await;
    tokio::time::sleep_until(then).await;
    let budget = Duration::new(3, 0);
    let deadline = Instant::now() + Duration::from_secs(30);
    std::thread::sleep(step); // timed:
}
RS
commit "$d" "each form of a timed wait"
expect 0 "time::sleep(, sleep_until(, a Duration literal, and a reason left empty are each listed" "$d" \
  "5 timed wait(s)"

d="$(repo timed-in-cfg-test)"
mkdir -p "$d/crates/x/src"
cat > "$d/crates/x/src/lib.rs" <<'RS'
pub fn backoff() -> Duration {
    std::thread::sleep(Duration::from_millis(1));
    Duration::from_secs(1)
}

#[cfg(test)]
fn helper() {
    std::thread::sleep(Duration::from_millis(2));
}

pub fn after_the_helper() {
    std::thread::sleep(Duration::from_millis(3));
}

#[cfg(test)]
mod tests {
    #[test]
    fn a() {
        let brace = "}";
        let close = '}';
        // }
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[cfg(not(test))]
fn production() {
    std::thread::sleep(Duration::from_millis(5));
}
RS
commit "$d" "sleeps in production code and in test code"
expect 0 "a sleep in a #[cfg(test)] item is listed, past braces in a string, a character or a comment" "$d" \
  "crates/x/src/lib.rs:22:         std::thread::sleep("
expect 0 "a sleep in a #[cfg(test)] function is listed" "$d" "crates/x/src/lib.rs:8:     std::thread::sleep("
expect 0 "production code before, between and after the #[cfg(test)] items is not read" "$d" "2 timed wait(s)"

d="$(repo timed-in-test-support)"
mkdir -p "$d/crates/x/src" "$d/tools"
printf 'pub fn settle() {\n    std::thread::sleep(Duration::from_millis(1));\n}\n' > "$d/crates/x/src/test_support.rs"
printf 'fn main() {\n    std::thread::sleep(Duration::from_millis(1));\n}\n' > "$d/tools/main.rs"
commit "$d" "a sleep in test support, and one in a tool"
expect 0 "a file of test support under src/ is test code; a tool outside crates/ is not read" "$d" \
  "1 timed wait(s) added to the tests"
expect 0 "the file of test support is the one listed" "$d" "crates/x/src/test_support.rs:2:"

d="$(repo timed-removed)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    std::thread::sleep(Duration::from_millis(500));\n}\n' > "$d/crates/x/tests/a.rs"
commit "$d" "a test that sleeps"
git -C "${d:?}" tag slept
printf 'fn a() {\n    common::wait_until("it", || it()).await;\n}\n' > "$d/crates/x/tests/a.rs"
commit "$d" "a test that waits for its event"
expect 0 "a sleep replaced by a wait through the waiter is not listed" "$d" "nothing to report" slept

# The exemptions read the whole statement, as rustfmt breaks it over lines, and a reason on the
# comment line above; a statement that ended above the line exempts nothing.
d="$(repo timed-statements-over-lines)"
mkdir -p "$d/crates/x/tests"
cat > "$d/crates/x/tests/a.rs" <<'RS'
async fn a() {
    assert_eq!(
        backoff.at_least_a_step(Duration::from_secs(30)),
        Duration::from_secs(30)
    );
    tokio::time::timeout(
        Duration::from_secs(10),
        session.next(),
    )
    .await;
    // timed: the race this test provokes
    std::thread::sleep(Duration::from_millis(5));
    let deadline = Instant::now() + Duration::from_secs(30);
}
RS
commit "$d" "statements over lines, and a reason above"
expect 0 "an assertion or a timeout over lines, and a reason above, exempt; an ended one does not" \
  "$d" "1 timed wait(s)"
expect 0 "the line after an ended statement is listed" "$d" "crates/x/tests/a.rs:13:"

# A test file moved is no line added: the sleeps it carries over are not listed, a new one is.
d="$(repo timed-moved)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    std::thread::sleep(Duration::from_millis(500));\n    let x = 1;\n    let y = 2;\n}\n' \
  > "$d/crates/x/tests/a.rs"
commit "$d" "a test that sleeps"
git -C "${d:?}" tag sleeping
git -C "${d:?}" mv crates/x/tests/a.rs crates/x/tests/b.rs
printf 'fn c() {\n    std::thread::sleep(Duration::from_millis(1));\n}\n' >> "$d/crates/x/tests/b.rs"
commit "$d" "move it and add a sleep"
expect 0 "a moved test file's sleeps are not listed again" "$d" "1 timed wait(s)" sleeping
expect 0 "the sleep the move adds is" "$d" "crates/x/tests/b.rs:7:" sleeping

# A split that git sees as no rename: the old file stays, and the new one is mostly new. The waits
# it carries over, at another indent and into a #[cfg(test)] item too, are moved, not added; a
# wait whose text changed is added, and so is a second copy of one wait the change removed once.
d="$(repo timed-split)"
mkdir -p "$d/crates/x/tests" "$d/crates/y/src"
cat > "$d/crates/x/tests/a.rs" <<'RS'
fn kept() {
    let x = 1;
}

fn moved() {
    std::thread::sleep(Duration::from_millis(500));
    let deadline = Duration::from_secs(9);
}

fn changed() {
    std::thread::sleep(Duration::from_millis(20));
}

fn indented() {
    std::thread::sleep(Duration::from_millis(7));
}
RS
commit "$d" "the tests before the split"
git -C "${d:?}" tag split
cat > "$d/crates/x/tests/a.rs" <<'RS'
fn kept() {
    let x = 1;
}
RS
{
  printf 'fn n%s() {\n    let v = %s;\n}\n' 1 1 2 2 3 3 4 4
  cat <<'RS'
fn moved() {
    std::thread::sleep(Duration::from_millis(500));
    let deadline = Duration::from_secs(9);
}

fn copied() {
    std::thread::sleep(Duration::from_millis(500));
}
RS
} > "$d/crates/x/tests/b.rs"
cat > "$d/crates/y/src/lib.rs" <<'RS'
pub fn run() {}

#[cfg(test)]
mod tests {
    fn changed() {
            std::thread::sleep(Duration::from_millis(25));
    }

    fn indented() {
            std::thread::sleep(Duration::from_millis(7));
    }
}
RS
commit "$d" "split the tests over two files"
expect 0 "a split carries waits into another file unread, at another indent too" "$d" \
  "2 timed wait(s)" split
expect 0 "a second copy of a wait the split removed once is added" "$d" \
  "timed wait added: crates/x/tests/b.rs:19:     std::thread::sleep(" split
expect 0 "a wait whose text the split changed is added" "$d" \
  "timed wait added: crates/y/src/lib.rs:6:             std::thread::sleep(Duration::from_millis(25" \
  split
flag=(--require)
expect 1 "--require: a moved sleep passes, a changed or a copied one fails" "$d" \
  "2 sleep(s) added to the tests without a reason fail" split
flag=()

# The three ends of a #[cfg(test)] item: a ';' without braces, braces after a signature over lines
# and a where clause, and the attribute's other forms such as all(test, unix).
d="$(repo timed-cfg-test-forms)"
mkdir -p "$d/crates/x/src"
cat > "$d/crates/x/src/lib.rs" <<'RS'
#[cfg(test)]
mod tests;

pub fn first() {
    std::thread::sleep(Duration::from_millis(1));
}

#[cfg(test)]
fn helper<T>(
    a: u32,
    b: T,
) -> u32
where
    T: Clone,
{
    std::thread::sleep(Duration::from_millis(2));
    a
}

pub fn second() {
    std::thread::sleep(Duration::from_millis(3));
}

#[cfg(all(test, unix))]
fn on_unix() {
    std::thread::sleep(Duration::from_millis(4));
}

pub fn third() {
    std::thread::sleep(Duration::from_millis(5));
}
RS
commit "$d" "the forms of a cfg(test) item"
expect 0 "a braceless item ends at its ';', a signature over lines at its closing brace" "$d" \
  "2 timed wait(s)"
expect 0 "the item behind a signature and a where clause is read" "$d" "crates/x/src/lib.rs:16:"
expect 0 "an all(test, unix) item is read" "$d" "crates/x/src/lib.rs:26:"

# A #[cfg(test)] field of a function-pointer type ends at its ',': the 'fn' that opens an item is
# read at the start of the item only, and the production code after the field is not read.
d="$(repo timed-cfg-test-field)"
mkdir -p "$d/crates/x/src"
cat > "$d/crates/x/src/lib.rs" <<'RS'
struct S {
    #[cfg(test)]
    hook: fn(u8),
    other: u8,
}

pub fn prod() {
    std::thread::sleep(Duration::from_millis(1));
}
RS
commit "$d" "a cfg(test) field of a function-pointer type"
expect 0 "a #[cfg(test)] field of type fn(u8) ends at its ','" "$d" "nothing to report"

# A comment line within a statement does not end it.
d="$(repo timed-comment-in-a-statement)"
mkdir -p "$d/crates/x/tests"
cat > "$d/crates/x/tests/a.rs" <<'RS'
fn a() {
    assert_eq!(
        // the first step, whole
        backoff.next(),
        Duration::from_secs(1)
    );
}
RS
commit "$d" "an assertion with a comment line"
expect 0 "a comment line between assert_eq!( and its Duration keeps the exemption" "$d" \
  "nothing to report"

# A list of candidates beyond what one environment variable holds, 128 KiB, is read whole.
d="$(repo timed-many)"
mkdir -p "$d/crates/x/tests"
{
  echo 'fn a() {'
  for ((i = 0; i < 2500; i++)); do
    echo "    std::thread::sleep(std::time::Duration::from_millis($i)); // a line of some length"
  done
  echo '}'
} > "$d/crates/x/tests/a.rs"
commit "$d" "many sleeps"
expect 0 "2500 sleeps, a list larger than an environment variable holds, are each listed" "$d" \
  "2500 timed wait(s)"

# --- the cases of --require (DEV-tests-nextest-events-chromium)
# ------------------------------------

d="$(repo require-sleep)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    std::thread::sleep(Duration::from_millis(10));\n}\n' > "$d/crates/x/tests/a.rs"
commit "$d" "a test that sleeps without a reason"
flag=(--require)
expect 1 "--require: a sleep without a reason fails and is named by file and line" "$d" \
  "timed wait added (fails): crates/x/tests/a.rs:2:     std::thread::sleep("
expect 1 "--require: the failure is counted" "$d" "1 sleep(s) added to the tests without a reason fail"
flag=()
expect 0 "without --require the same sleep is listed and passes" "$d" \
  "timed wait added: crates/x/tests/a.rs:2:     std::thread::sleep("

d="$(repo require-sleep-with-its-reason)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    // timed: the race this test provokes\n    std::thread::sleep(Duration::from_millis(10));\n}\n' \
  > "$d/crates/x/tests/a.rs"
commit "$d" "a test that sleeps with its reason"
flag=(--require)
expect 0 "--require: a sleep with its reason above passes" "$d" "nothing to report"

d="$(repo require-sleep-named-in-text)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    // the old way, std::thread::sleep(d), was flaky\n    let s = "tokio::time::sleep(";\n}\n' \
  > "$d/crates/x/tests/a.rs"
commit "$d" "a test that names a sleep in a comment and a string"
flag=(--require)
expect 0 "--require: a sleep named in a comment or a string is no call and passes" "$d" ""

d="$(repo require-literal-summary)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    let lease = Duration::from_secs(30);\n}\n' > "$d/crates/x/tests/a.rs"
commit "$d" "a test that holds a lease term"
flag=(--require)
expect 0 "--require: a pass says that a listed literal is left for review" "$d" \
  "no sleep added without a reason; 1 Duration literal(s) listed for review"

d="$(repo require-empty-reason)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    // timed:\n    std::thread::sleep(Duration::from_millis(10));\n}\n' \
  > "$d/crates/x/tests/a.rs"
commit "$d" "a test that sleeps under an empty reason"
expect 1 "--require: an empty '// timed:' is no reason, and the sleep fails" "$d" \
  "timed wait added (fails): crates/x/tests/a.rs:3:"

d="$(repo require-literal)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    let term = Duration::from_secs(30);\n    lease(term);\n}\n' > "$d/crates/x/tests/a.rs"
commit "$d" "a test that hands a lease its term"
expect 0 "--require: a Duration literal without a reason is listed and passes" "$d" \
  "timed wait added: crates/x/tests/a.rs:2:     let term"

# A sleep a rename carries over, and one in a test the change does not touch, are not added.
d="$(repo require-not-added)"
mkdir -p "$d/crates/x/tests"
printf 'fn a() {\n    std::thread::sleep(Duration::from_millis(1));\n    let x = 1;\n    let y = 2;\n}\n' \
  > "$d/crates/x/tests/a.rs"
printf 'fn c() {\n    std::thread::sleep(Duration::from_millis(2));\n}\n' > "$d/crates/x/tests/c.rs"
commit "$d" "two tests that sleep"
git -C "${d:?}" tag sleeping
git -C "${d:?}" mv crates/x/tests/a.rs crates/x/tests/b.rs
printf 'fn d() {}\n' >> "$d/crates/x/tests/b.rs"
commit "$d" "move one and add a line"
expect 0 "--require: a sleep a rename carries over and one outside the change pass" "$d" \
  "nothing to report" sleeping

d="$(repo same-commit)"
expect 0 "--require: base and head the same commit" "$d" "base and head are the same commit"
flag=()
expect 0 "base and head the same commit" "$d" "base and head are the same commit"

check "check-all.sh runs the sensor with --require" \
  grep -qx -- 'run "Timed waits check" scripts/sensor-timed-waits.sh --require' \
  "$ROOT/scripts/check-all.sh"
# shellcheck disable=SC2016 # the step's "$BASE" is the text the workflow holds, not expanded here
check "checks.yml runs the sensor with --require against the base" \
  grep -qx -- '        run: bash scripts/sensor-timed-waits.sh --require "$BASE"' \
  "$ROOT/.github/workflows/checks.yml"
check "check-all.sh runs the self-test" \
  grep -qx -- 'run "Timed waits sensor self-test" scripts/test-sensor-timed-waits.sh' \
  "$ROOT/scripts/check-all.sh"

# --- summary ---------------------------------------------------------------------------------

summary "Timed waits sensor self-test"
