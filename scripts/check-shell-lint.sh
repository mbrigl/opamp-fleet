#!/usr/bin/env bash
#
# Shell lint of the project's own scripts: ShellCheck over every shell script git lists that the
# template's ShellCheck check does not hold. These are every '*.sh' file git does not ignore, and
# the Linux packages' maintainer scripts under packaging/linux/, which run as root inside every
# `apt` and `dnf` transaction; their `#!/bin/sh` line makes ShellCheck hold them to POSIX sh
# (CLT-accounts-network-and-sysusers). A `.conf` file there is data the packages ship, such as a
# `sysusers.d` entry, and no script. The files come from git, so a new script is linted without a
# list to extend, and a script under .scratch/ or a build directory the project ignores is not.
# ShellCheck runs with -x: a sourced file outside the list is followed, not reported as SC1091.
#
# The template's scripts lie in the list too; ShellCheck reads them twice, which costs a second.
# Without shellcheck on PATH the check fails, as the template's does: the Dev Container installs it
# (.devcontainer/devcontainer.json), and the runner image of CI ships it.
#
# Usage:
#     scripts/check-shell-lint.sh [--root <dir>]
# It reads the repository it lives in; --root names another, as its self-test does with each
# fixture. Exit code 0 when every script passes, 1 on a finding, a missing shellcheck or a root git
# cannot list, and 2 on an argument it does not read.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-shell-lint.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

if ! command -v shellcheck > /dev/null 2>&1; then
  echo "Shell lint FAILED: shellcheck is not on PATH (https://www.shellcheck.net)." >&2
  exit 1
fi

# A list git cannot give is an error, not an empty lint.
if ! git -C "$ROOT" rev-parse --is-inside-work-tree > /dev/null 2>&1; then
  echo "Shell lint FAILED: $ROOT is no git repository; git lists the files the lint reads." >&2
  exit 1
fi
scripts=()
while IFS= read -r -d '' f; do
  [[ -f "$ROOT/$f" ]] && scripts+=("$f")
done < <(git -C "$ROOT" ls-files -z --cached --others --exclude-standard -- \
  '*.sh' 'packaging/linux/*' ':!packaging/linux/*.conf' | sort -zu)

if ((${#scripts[@]} == 0)); then
  echo "Shell lint passed (no shell script)."
  exit 0
fi
if ! (cd "$ROOT" && shellcheck -x -- "${scripts[@]}"); then
  echo "Shell lint FAILED: ShellCheck reports the findings above." >&2
  exit 1
fi
echo "Shell lint passed (${#scripts[@]} scripts)."
