# shellcheck shell=bash
# What a script that builds with Cargo does first in a run of the gate, whether 'nuc gate' or
# scripts/check-all.sh started it: neither can do it for the script, since 'nuc gate' reads only
# the 'run' lines of the list. Sourced after scripts/lib/root.sh, whose enter_root stands in the
# root of the checkout. A script started by hand, outside a run, does none of it, nor does
# a job of CI, which builds one thing from a fresh checkout.
#
#   space    A full disk fails the build with a linker bus error or ENOSPC, which reads as a
#            failure of the code. So the first build of a run reads the free space of the file
#            system that holds the target directory, and with less than FLEET_MIN_FREE_GB, by
#            default 20, every build of the run fails and says what is free where. BUILD_FREE_GB
#            stands in for the space found, for the self-test.
#   touch    A target directory may be shared with another checkout of the repository: one outside
#            the checkout, as a linked worktree builds into the main checkout's target, and the
#            checkout's own where the repository has another worktree, which may build into it.
#            Cargo takes a build that another checkout left there as fresh where this checkout's
#            sources are older than it, and the checks would test that code. So the first build of a
#            run touches every tracked file, and each crate of the workspace is compiled again.
#   alone    A test schema of a store fsyncs every new relation file, and beside the writes of a
#            build each sync takes seconds, so opening a schema outlasts the tests' timeout. So a
#            build holds a lock it shares with the other builds, and a store check holds it alone.
#            Without flock, as on macOS, the builds of a run do not wait for each other.
#
# scripts/test-lib-build.sh holds it.

# build_target — prints the target directory the build writes to, as cargo metadata names it from
# the checkout, which reads CARGO_TARGET_DIR and the build.target-dir of a Cargo configuration.
# JSON escapes a quote or a backslash, so a path with one is not read. Where cargo metadata names
# none, it is CARGO_TARGET_DIR, else target in the checkout, its '.' and '..' steps resolved by
# name.
build_target() {
  local target="" step path=""
  local -a steps
  if [[ -f Cargo.toml ]] && command -v cargo > /dev/null 2>&1; then
    target="$(cargo metadata --format-version 1 --no-deps 2> /dev/null \
      | sed -n 's/.*"target_directory":"\([^"\\]*\)".*/\1/p' || true)"
  fi
  [[ -n "$target" ]] || target="${CARGO_TARGET_DIR:-target}"
  [[ "$target" == /* ]] || target="$(pwd -P)/$target"
  IFS=/ read -r -a steps <<< "$target"
  for step in "${steps[@]}"; do
    case "$step" in
      "" | .) ;;
      ..) path="${path%/*}" ;;
      *) path+="/$step" ;;
    esac
  done
  printf '%s\n' "${path:-/}"
}

# build_first — the space and the touch, for the first build of a run; returns 1 on a short disk.
build_first() {
  local min="${FLEET_MIN_FREE_GB:-20}" target probe free
  if [[ ! "$min" =~ ^[0-9]{1,9}$ ]]; then
    echo "build: FLEET_MIN_FREE_GB must be a number of GB, not '$min'" >&2
    return 1
  fi
  # Read in base 10: a leading zero would make bash read it as octal.
  min=$((10#$min))
  target="$(build_target)"
  if ((min > 0)); then
    probe="$target"
    while [[ ! -d "$probe" ]]; do probe="${probe%/*}"; [[ -n "$probe" ]] || probe=/; done
    free="${BUILD_FREE_GB:-$(df -Pk "$probe" | awk 'NR == 2 { print int($4 / 1048576) }')}"
    if ((free < min)); then
      echo "build: only $free GB free on the file system of $target; the build needs $min GB." \
        "Reclaim space with 'cargo clean', or by removing target/debug/incremental and old target" \
        "directories in /tmp, or set FLEET_MIN_FREE_GB lower on a smaller machine." >&2
      return 1
    fi
  fi
  if [[ "$target" != "$(pwd -P)"/* ]]; then
    echo "build: the target directory $target lies outside the checkout, so its tracked files" \
      "were touched first."
  elif (($(git worktree list --porcelain 2> /dev/null | grep -c '^worktree ') > 1)); then
    echo "build: another worktree of the repository may build into the target directory $target," \
      "so the checkout's tracked files were touched first."
  else
    return 0
  fi
  git ls-files -z | xargs -0 touch -c -h --
}

# enter_build <beside|alone> — call it before the first cargo command that builds, with 'alone' in a
# check that no build may run beside. Exits 1 on a short disk. The run is named by the process that holds
# the gate's lock and by the second it started, since a process id comes back. The lock and the
# state lie in the git directory of the checkout, and the lock goes when the script ends.
enter_build() {
  local holder="${NUC_GATE_LOCK_HOLDER:-${CHECK_ALL_LOCK_HOLDER:-}}" dir run state
  [[ -n "$holder" && "${CI:-}" != true ]] || return 0
  dir="$(git rev-parse --absolute-git-dir)/build-gate"
  mkdir -p "$dir"
  run="$holder $(ps -o lstart= -p "$holder" 2> /dev/null || true)"
  exec 7> "$dir/first.lock" 8> "$dir/builds.lock"
  if command -v flock > /dev/null 2>&1; then flock 7; fi
  state="$(cat "$dir/run" 2> /dev/null || true)"
  if [[ "$state" == "$run|short" ]]; then
    echo "build: the disk is short of space, as the first build of this run says." >&2
    exit 1
  elif [[ "$state" != "$run|ready" ]]; then
    if ! build_first; then
      echo "$run|short" > "$dir/run"
      exit 1
    fi
    echo "$run|ready" > "$dir/run"
  fi
  exec 7>&-
  if command -v flock > /dev/null 2>&1; then
    if [[ "$1" == alone ]]; then flock -x 8; else flock -s 8; fi
  fi
}
