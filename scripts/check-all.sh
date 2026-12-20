#!/usr/bin/env bash
#
# Runs every consistency check this repository enforces, in one command.
#
# AGENTS.md §5 requires these checks to pass before pushing. This script is the local equivalent
# of .github/workflows/checks.yml; the rule docs/check-lists of check-docs.sh holds the two lists,
# the required status checks named in CONTRIBUTING.md, and the scripts under scripts/ together. A
# script that runs on a human's instruction only is named on an '# On instruction:' line below,
# and a workflow that publishes rather than checks, such as a release, on a '# Not a gate:' line.
#
# Every check runs even after an earlier one fails, so a single run reports everything that is
# wrong instead of the first thing. The exit code is what a pre-push decision is made on.
#
# A check or self-test that passes shows its last line, its summary, and any line that says it
# skipped something, such as the shell lint without ShellCheck; so does a sensor run with
# --require, which is a check (NUC-checks-are-bash §4). A sensor shows its first line, the
# headline that says what it found, and how many more lines its report has, blank ones not
# counted. One that fails shows all it printed. A session reads every line a run prints, so a
# green run costs a line a check. With --verbose every check and sensor shows all it printed; the
# reviewer is handed that output. Each label is followed by the whole seconds the check ran, and
# the run names the slowest and its own time before its result, so a slow check or a slow
# platform shows in every local run; CI runs each script as a step of its own and shows the
# step's time. A check skipped in changed mode shows no time.
#
# With --changed, a self-test (scripts/test-*.sh) runs only where the branch changed what it
# tests: the self-test itself or a path its '# Inputs:' header line names, changed in the working
# tree against the merge base with origin/main, else main, untracked files included. A path in
# that line is a file, or with a trailing '/' a directory. A self-test without the line or naming
# a path that does not exist runs, and so does everything on main or without such a merge base.
# The checks, the sensors, and a project's build, test, and lint always run. The hooks run this
# mode before a push and on the conclusion of a conflicted merge; CI runs every self-test, so what
# is skipped here is still decided before anything reaches main.
#
# Pure bash + coreutils/git, and the Rust toolchain for scripts/check-rust.sh and, where it is
# there, to read the target directory. The individual checks state their own dependencies — the
# shell lint needs ShellCheck and skips itself with a notice where it is missing.
#
# Usage:
#     scripts/check-all.sh [--changed] [--verbose]   (or: bash scripts/check-all.sh …)
# A green run on a clean working tree records the tree of HEAD where the pre-push hook keeps the
# trees the checks passed on, 'checks-green-trees' of the repository's git directory, so a push of
# that tree does not run the checks a second time. A tree that changed during the run, or a run on
# a tree with changes or untracked files, records nothing.
#
# A run touches the checkout's tracked files before any check starts where its target directory
# may hold another checkout's build, so that no such build is reused: where the target directory
# lies outside the checkout, or where the repository has another worktree, which may build into
# it. A single clone that builds into its own target directory keeps its incremental builds. The
# target directory is the one 'cargo metadata' names, which reads CARGO_TARGET_DIR and the
# build.target-dir of a Cargo configuration; without a Cargo.toml or cargo, where cargo metadata
# fails, or on a path with a quote or a backslash, it is CARGO_TARGET_DIR, else target in the
# checkout. Where rustup lacks the toolchain the checkout pins, cargo metadata installs it first.
#
# CHECK_ALL_JOBS=<n> runs at most n checks at once, 1 one after another; the default is the
# number of processors. FLEET_MIN_FREE_GB=<n> is the free space, in GB, the build needs on the
# file system of its target directory; the default is 20, and 0 turns the guard off.
# Exit code 0 when every check passes, 1 when any of them fails or the disk is short, 2 on an
# unknown argument, a CHECK_ALL_JOBS that is no number from 1 up, or a FLEET_MIN_FREE_GB that is
# no number.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/git.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/git.sh"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

changed_mode=0
verbose=0
for arg in "$@"; do
  case "$arg" in
    --changed) changed_mode=1 ;;
    --verbose) verbose=1 ;;
    *) echo "check-all: unknown argument '$arg' — usage: scripts/check-all.sh [--changed] [--verbose]" >&2; exit 2 ;;
  esac
done

# The tree of a clean working tree, read before any check, to record if the run is green.
green_tree=""
if [[ -z "$(git -C "$ROOT" status --porcelain 2>/dev/null)" ]]; then
  green_tree="$(git -C "$ROOT" rev-parse -q --verify 'HEAD^{tree}' 2>/dev/null || true)"
fi

# A full disk fails the build with a linker bus error or ENOSPC, which reads as a failure of the
# code. So the free space of the file system that holds the target directory is read before any
# check starts, and a short disk stops the run with what is free where. CHECK_ALL_FREE_GB stands
# in for the space found, for the self-test.
min_free="${FLEET_MIN_FREE_GB:-20}"
if [[ ! "$min_free" =~ ^[0-9]{1,9}$ ]]; then
  echo "check-all: FLEET_MIN_FREE_GB must be a number of GB, not '$min_free'" >&2
  exit 2
fi
# Read in base 10: a leading zero would make bash read it as octal.
min_free=$((10#$min_free))
# The target directory the build writes to, as cargo metadata names it from the checkout, where
# scripts/check-rust.sh runs cargo; it takes some 30 ms. JSON escapes a quote or a backslash, so a
# path with one is not read. Without it, or where cargo metadata fails, Cargo reads a relative
# CARGO_TARGET_DIR against the working directory, read without symlinks. Its '.' and '..' steps
# are resolved by name, so it compares with the checkout's path, as given or without symlinks.
target=""
if [[ -f "$ROOT/Cargo.toml" ]] && command -v cargo > /dev/null 2>&1; then
  target="$(cd "$ROOT" && cargo metadata --format-version 1 --no-deps 2> /dev/null \
    | sed -n 's/.*"target_directory":"\([^"\\]*\)".*/\1/p')"
fi
[[ -n "$target" ]] || target="${CARGO_TARGET_DIR:-$ROOT/target}"
[[ "$target" == /* ]] || target="$(pwd -P)/$target"
IFS=/ read -r -a steps <<< "$target"
target=""
for step in "${steps[@]}"; do
  case "$step" in
    "" | .) ;;
    ..) target="${target%/*}" ;;
    *) target+="/$step" ;;
  esac
done
target="${target:-/}"
if ((min_free > 0)); then
  probe="$target"
  while [[ ! -d "$probe" ]]; do probe="${probe%/*}"; [[ -n "$probe" ]] || probe=/; done
  free_gb="${CHECK_ALL_FREE_GB:-$(df -Pk "$probe" | awk 'NR == 2 { print int($4 / 1048576) }')}"
  if ((free_gb < min_free)); then
    echo "check-all: only $free_gb GB free on the file system of $target; the build needs $min_free GB. Reclaim space with 'cargo clean', or by removing target/debug/incremental and old target directories in /tmp, or set FLEET_MIN_FREE_GB lower on a smaller machine." >&2
    exit 1
  fi
fi

# A target directory may be shared with another checkout of the repository: one outside the
# checkout, as a linked worktree builds into the main checkout's target, and the checkout's own
# where the repository has another worktree, which may build into it. Cargo takes a build that
# another checkout left there as fresh where this checkout's sources are older than it, and the
# checks would test that code. So every tracked file is touched before any check starts, and the
# build compiles each crate of the workspace again.
worktrees="$(git -C "$ROOT" worktree list --porcelain 2> /dev/null | grep -c '^worktree ')"
if [[ "$target" != "$ROOT"/* && "$target" != "$(cd "$ROOT" && pwd -P)"/* ]]; then
  echo "check-all: the target directory $target lies outside the checkout, so its tracked files" \
    "were touched first."
  (cd "$ROOT" && git ls-files -z | xargs -0 touch -c -h --)
elif ((worktrees > 1)); then
  echo "check-all: another worktree of the repository may build into the target directory" \
    "$target, so the checkout's tracked files were touched first."
  (cd "$ROOT" && git ls-files -z | xargs -0 touch -c -h --)
fi

# The paths changed against the merge base with origin/main, else main, read once: the local
# main may lag the remote's, or a clone without the hooks may have moved it. On main, or without
# a merge base, changed mode is off and everything runs.
changed=()
if ((changed_mode)); then
  branch="$(git -C "$ROOT" symbolic-ref --short -q HEAD 2>/dev/null || true)"
  base="$(cd "$ROOT" && main_merge_base HEAD)"
  if [[ "$branch" == "main" || -z "$base" ]]; then
    changed_mode=0
  else
    # NUL-separated: on lines, git quotes a path with a special character, which then matches no
    # input.
    mapfile -d '' -t changed < <(
      git -C "$ROOT" diff -z --name-only --no-renames "$base" --
      git -C "$ROOT" ls-files -z --others --exclude-standard
    )
  fi
fi

# needs_run <script> — whether a script runs in changed mode: it is no self-test, it names no
# inputs or one that does not exist, or a changed path is the self-test or one of its inputs.
needs_run() {
  local script="$1" line path c
  local -a inputs
  [[ "$script" == scripts/test-*.sh ]] || return 0
  line="$(grep -m1 '^# Inputs:' "$ROOT/$script")" || return 0
  read -r -a inputs <<< "${line#"# Inputs:"}"
  ((${#inputs[@]})) || return 0
  for path in "${inputs[@]}"; do
    [[ -e "$ROOT/$path" ]] || return 0
  done
  for c in "${changed[@]}"; do
    [[ "$c" == "$script" ]] && return 0
    for path in "${inputs[@]}"; do
      if [[ "$path" == */ ]]; then
        [[ "$c" == "$path"* ]] && return 0
      else
        [[ "$c" == "$path" ]] && return 0
      fi
    done
  done
  return 1
}

# The checks run side by side, as many at once as the machine has processors, or as
# CHECK_ALL_JOBS says; 1 runs them one after another. Each writes to a file of its own, and the
# files are printed in the order of the list below once all have finished, so the output reads as
# a run one after another would. A check therefore depends on no other and writes nowhere another
# reads: the self-tests build their fixtures in a directory of their own, and a run line added
# for a project's build keeps to the same. The two store steps are the exception: they run last,
# each alone (see alone() below). A runner stopped by a signal stops the checks it started and
# waits for them; what a check started in turn may outlive it.
max_jobs="${CHECK_ALL_JOBS:-$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)}"
if [[ ! "$max_jobs" =~ ^[1-9][0-9]*$ ]]; then
  echo "check-all: CHECK_ALL_JOBS is '$max_jobs', not a number of checks from 1 up" >&2
  exit 2
fi
out="$(mktemp -d)"
labels=() kinds=() running=0
# stop — on every exit, a signal's included: tell every job the runner still has to stop its
# check, the one started an instant before included, wait for them, and remove their files.
# shellcheck disable=SC2317 # run by the trap
stop() {
  local running_jobs
  running_jobs="$(jobs -p)"
  # shellcheck disable=SC2086 # one process id per word
  [[ -n "$running_jobs" ]] && kill -USR1 $running_jobs 2>/dev/null
  wait
  rm -rf "$out"
}
trap stop EXIT

# run <label> <script> [args...] — start one check, its output and exit code kept under $out. On
# a USR1 the subshell sends the check a TERM and waits for it, so stop() returns once each has
# ended; its trap stands before the check starts, so a USR1 never finds the check without it.
# The subshell's jobs name the check, as $! is not yet read when the USR1 comes right after the
# fork. The subshell traps USR1 and not TERM: a check forked and not yet running its script still
# has the subshell's traps, and would lose a TERM it trapped.
run() {
  local label="$1" script="$2" i="${#labels[@]}"
  shift 2
  labels+=("$label")
  kinds+=("$([[ "$script" == scripts/sensor-*.sh && " $* " != *" --require "* ]] && echo sensor || echo check)")
  if ((changed_mode)) && ! needs_run "$script"; then
    echo "skipped — neither it nor its inputs changed against main; CI runs it" > "$out/$i"
    echo 0 > "$out/$i.rc"
    return
  fi
  while ((running >= max_jobs)); do wait -n; running=$((running - 1)); done
  {
    start=$SECONDS
    trap 'kill $(jobs -p) 2>/dev/null; wait; exit 143' USR1
    bash "$ROOT/$script" "$@" > "$out/$i" 2>&1 &
    wait "$!"
    echo $? > "$out/$i.rc"
    echo $((SECONDS - start)) > "$out/$i.s"
  } &
  running=$((running + 1))
}

# alone — wait until every check started so far has ended, so the next one starts by itself. A
# check skipped in changed mode started nothing, so it is not waited for.
alone() {
  wait
  running=0
}

run "Documentation self-test" scripts/test-check-docs.sh
run "Protocol Baseline self-test" scripts/test-check-protocol-baseline.sh
run "Documentation consistency" scripts/check-docs.sh
run "Project documentation self-test" scripts/test-check-project-docs.sh
run "Project documentation" scripts/check-project-docs.sh
# It reads the network, and says so and skips without one.
run "Protocol Baseline" scripts/check-protocol-baseline.sh
run "Manual check self-test" scripts/test-check-manual.sh
run "Manual cites no ADR" scripts/check-manual.sh
run "Normalize map self-test" scripts/test-normalize-remap.sh
# The readiness script rebases a branch on a human's instruction, as step 7 of
# Integration branches in CONTRIBUTING.md; its self-test runs here.
# On instruction: scripts/ready-for-main.sh
run "Readiness script self-test" scripts/test-ready-for-main.sh
# The drop script moves main and deletes a branch on a human's instruction, as step 8 of the
# Integration branches of CONTRIBUTING.md; its self-test runs here.
# On instruction: scripts/drop-merged-branch.sh
run "Drop script self-test" scripts/test-drop-merged-branch.sh
# The development PKI script makes keys on a maintainer's instruction, below; its self-test runs
# here.
run "Development PKI self-test" scripts/test-dev-pki.sh
run "Traceability self-test" scripts/test-check-traceability.sh
run "Traceability" scripts/check-traceability.sh
run "Named test markers self-test" scripts/test-check-named-test-markers.sh
run "Named test markers" scripts/check-named-test-markers.sh
run "Dev Container self-test" scripts/test-check-devcontainer.sh
run "Dev Container" scripts/check-devcontainer.sh
run "Tests-kept sensor self-test" scripts/test-sensor-tests-kept.sh
run "Tests-kept sensor" scripts/sensor-tests-kept.sh
run "Timed waits sensor self-test" scripts/test-sensor-timed-waits.sh
run "Timed waits check" scripts/sensor-timed-waits.sh --require
run "Comment width self-test" scripts/test-check-comment-width.sh
run "Comment width" scripts/check-comment-width.sh
run "Moved paths self-test" scripts/test-check-moved-paths.sh
run "Moved paths" scripts/check-moved-paths.sh
run "Binding ADRs sensor self-test" scripts/test-sensor-binding-adrs.sh
run "Binding ADRs sensor" scripts/sensor-binding-adrs.sh
run "Plain rules sensor self-test" scripts/test-sensor-plain-rules.sh
run "Plain rules check" scripts/sensor-plain-rules.sh --require
run "Revision-due sensor self-test" scripts/test-sensor-revision-due.sh
run "Revision-due sensor" scripts/sensor-revision-due.sh
run "Plan frontier sensor self-test" scripts/test-sensor-plan-frontier.sh
run "Plan frontier sensor" scripts/sensor-plan-frontier.sh
run "Backlog sensor self-test" scripts/test-sensor-backlog.sh
run "Backlog sensor" scripts/sensor-backlog.sh
run "Action references sensor self-test" scripts/test-sensor-action-refs.sh
run "Action references sensor" scripts/sensor-action-refs.sh
run "Cited commits sensor self-test" scripts/test-sensor-cited-commits.sh
run "Cited commits sensor" scripts/sensor-cited-commits.sh
run "Implements sensor self-test" scripts/test-sensor-implements-adrs.sh
run "Implements sensor" scripts/sensor-implements-adrs.sh
run "Review binding sensor self-test" scripts/test-sensor-review-binding.sh
run "Review binding sensor" scripts/sensor-review-binding.sh
run "Changelog sensor self-test" scripts/test-sensor-changelog.sh
run "Changelog sensor" scripts/sensor-changelog.sh
run "Action reference self-test" scripts/test-check-action-refs.sh
run "Action references" scripts/check-action-refs.sh
run "Build hardening self-test" scripts/test-check-build-hardening.sh
run "Build hardening" scripts/check-build-hardening.sh
run "Fuzz target self-test" scripts/test-check-fuzz-targets.sh
run "Fuzz targets" scripts/check-fuzz-targets.sh
# The store checks themselves run last, below.
run "Store check self-test" scripts/test-check-store.sh
run "Fixture isolation" scripts/test-fixture-isolation.sh
# The repository settings sensor reads GitHub and runs on a human's instruction
# (NUC-checks-are-bash §7); its self-test runs here.
# On instruction: scripts/sensor-repo-settings.sh
run "Repository settings sensor self-test" scripts/test-sensor-repo-settings.sh
# The work measures sensor reads the pull requests on GitHub and runs on a human's instruction
# (NUC-checks-are-bash §7); its self-test runs here.
# On instruction: scripts/sensor-work-measures.sh
run "Work measures sensor self-test" scripts/test-sensor-work-measures.sh
# The release notes sensor reads the pull requests on GitHub and runs on a human's instruction
# (NUC-checks-are-bash §7); its self-test runs here.
# On instruction: scripts/sensor-release-notes.sh
run "Release notes sensor self-test" scripts/test-sensor-release-notes.sh
# The red commits sensor runs the checks of every commit it reads and runs on a human's
# instruction for its cost (NUC-checks-are-bash §7); its self-test runs here.
# On instruction: scripts/sensor-red-commits.sh
run "Red commits sensor self-test" scripts/test-sensor-red-commits.sh
run "Check runner self-test" scripts/test-check-all.sh
run "Git hooks self-test" scripts/test-git-hooks.sh
run "Shell lint self-test" scripts/test-check-shell.sh
run "Shell lint" scripts/check-shell.sh
run "Rust check self-test" scripts/test-check-rust.sh
# The Rust check takes the changed mode too, and then checks the affected crates only
# (DEV-local-pq-tests-what-differs); CI runs it on the whole workspace.
rust_mode=()
((changed_mode)) && rust_mode=(--changed)
run "Build, test and lint" scripts/check-rust.sh ${rust_mode[@]+"${rust_mode[@]}"}
# The development tools a maintainer runs by hand: the development PKI, the toolchain's extra
# tools, the test Configurations of a development Server, and the vendored Shiki bundle.
# On instruction: scripts/dev-pki.sh
# On instruction: scripts/install_tools.sh
# On instruction: scripts/seed_test_configs.sh
# On instruction: scripts/vendor-shiki.sh
# The gates the other workflows run. On Linux the Client's platform check lints the Client for
# Windows through cargo-xwin, and says so and skips without cargo-xwin or its target; no CI job
# runs it on Linux. Each of the others says so and skips where this machine lacks what it needs — a
# store named in the environment, Zig and cargo-zigbuild, cargo-deny, cargo-fuzz, Go,
# otelcol-contrib, a throwaway machine, the G-20 stack — and fails instead in a CI run, where a skip
# would read as a pass.
run "Client platform check self-test" scripts/test-check-client-platform.sh
run "Client on its platform" scripts/check-client-platform.sh
# In changed mode, a release build runs only where the program or a crate it links changed
# (DEV-local-pq-tests-what-differs §8); CI builds both on every pull request.
run "Release build check self-test" scripts/test-check-release-build.sh
run "Release build of the Client" scripts/check-release-build.sh ${rust_mode[@]+"${rust_mode[@]}"} fleet-agent
run "Release build of the Server" scripts/check-release-build.sh ${rust_mode[@]+"${rust_mode[@]}"} fleet-server
run "Release build of the HA Server" scripts/check-release-build.sh ${rust_mode[@]+"${rust_mode[@]}"} fleet-server-ha
run "Glibc floor check self-test" scripts/test-check-glibc-floor.sh
run "Glibc floor of the Client" scripts/check-glibc-floor.sh
run "Supply chain" scripts/check-deny.sh
run "Fuzzing" scripts/check-fuzz.sh
run "Interop with opamp-go and the Collector" scripts/check-interop.sh
run "Service smoke test" scripts/check-service-smoke.sh
run "G-20 failover and load" scripts/check-g20.sh
# The store checks run last, each alone. A test schema fsyncs every new relation file, and beside
# the builds' writes each sync takes seconds, so opening a schema outlasts the tests' timeout. With
# a bucket named, both run the Server's tests against the same stores.
alone
run "S3 store" scripts/check-store.sh s3
alone
run "PostgreSQL store" scripts/check-store.sh postgres
# The release publishes; it is no gate, and check-build-hardening.sh holds its steps.
# Not a gate: .github/workflows/release.yml

wait

failed=()
slowest="" slowest_s=-1
for i in "${!labels[@]}"; do
  # The seconds the check ran, after its label; a check skipped in changed mode did not run.
  secs="$(cat "$out/$i.s" 2>/dev/null)" took=""
  if [[ -n "$secs" ]]; then
    took=" ($secs s)"
    ((secs > slowest_s)) && slowest="${labels[i]}" slowest_s="$secs"
  fi
  if [[ "$(cat "$out/$i.rc" 2>/dev/null)" != 0 ]]; then
    failed+=("${labels[i]}")
  elif ((!verbose)) && [[ "${kinds[i]}" == check ]]; then
    last="$(grep -v '^[[:space:]]*$' "$out/$i" | tail -n 1)"
    printf 'ok: %s%s%s\n' "${labels[i]}" "$took" "${last:+ — $last}"
    grep -iE 'skip' "$out/$i" | grep -vxF -- "$last" | sed 's/^/    /'
    continue
  elif ((!verbose)); then
    first="$(grep -m1 -v '^[[:space:]]*$' "$out/$i")"
    more="$(grep -cv '^[[:space:]]*$' "$out/$i")"
    more=$((more - 1))
    printf 'sensor: %s%s%s%s\n' "${labels[i]}" "$took" "${first:+ — $first}" \
      "$( ((more > 0)) && echo " (+$more line$( ((more == 1)) || echo s); --verbose shows them)")"
    continue
  fi
  printf '\n==> %s%s\n' "${labels[i]}" "$took"
  cat "$out/$i"
done

printf '\n'
[[ -n "$slowest" ]] && echo "Slowest: $slowest, $slowest_s s; the run took $SECONDS s."
if ((${#failed[@]})); then
  echo "FAILED:" >&2
  printf '  - %s\n' "${failed[@]}" >&2
  exit 1
fi
if [[ -n "$green_tree" && -z "$(git -C "$ROOT" status --porcelain 2>/dev/null)" \
      && "$(git -C "$ROOT" rev-parse -q --verify 'HEAD^{tree}' 2>/dev/null)" == "$green_tree" ]]; then
  green="$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)/checks-green-trees"
  { grep -vxF "$green_tree" "$green" 2>/dev/null | tail -n 49; echo "$green_tree"; } > "$green.$$" \
    && mv "$green.$$" "$green"
fi
echo "All checks passed."
