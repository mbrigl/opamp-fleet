#!/usr/bin/env bash
#
# Fixups check of a pull request into main (NUC-main-only-via-pr §4, §5).
#
# main keeps what it merges, and nobody rewrites it. So a fixup reaches it only if a branch carries
# one into it: a commit whose subject starts with 'fixup!', 'squash!', or 'amend!', which a rework
# folds into the commit it fixes before the pull request into main merges (CONTRIBUTING.md,
# Integration branches, steps 4 and 7). The check fails on each such commit a pull request into
# main adds, naming it.
#
# It judges only a pull request into main. A ticket branch that integrates on a feat/ branch, and
# the feat/ branch until its rebuild by topic, carry the fixups review/after-review.md asks
# for. So without a pull request into main, as the git hooks and scripts/check-all.sh run it, it
# names nothing to judge and passes. CI hands it the pull request: the branch it goes into, its
# base, and its head. It reads only the commits after the base, so the fixups main holds already
# are none of its business.
#
# Pure bash + git/coreutils. Usage:
#     scripts/check-fixups.sh [--root <dir>] [<into> <base> <head>]
# <into> is the branch the pull request goes into; an empty one, or none, is no pull request.
# The root defaults to this repository; scripts/test-check-fixups.sh passes fixtures.
# Exit code 0 when the check passes, 1 otherwise, and 2 on an argument it does not read, a root
# that is no directory, or a base or head that names no commit.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/check.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/check.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-fixups.sh [--root <dir>] [<into> <base> <head>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 3 "${ARGS[@]}"
into="${ARGS[0]:-}" base="${ARGS[1]:-}" head="${ARGS[2]:-}"

if [[ "$into" != main ]]; then
  echo "Fixups check passed: no pull request into main to judge${into:+ — this one goes into $into}. [history/check:none]"
  exit 0
fi
for ref in "$base" "$head"; do
  git -C "$ROOT" rev-parse --verify -q "$ref^{commit}" > /dev/null \
    || { echo "check-fixups.sh: '$ref' names no commit — usage: $usage" >&2; exit 2; }
done

n=0
while IFS= read -r line; do
  n=$((n + 1))
  [[ "${line#* }" =~ ^(fixup|squash|amend)!\  ]] \
    && add_error "${line%% *} '${line#* }': a fixup in a pull request into main, which keeps what it merges — fold it into the commit it fixes (NUC-main-only-via-pr §4) [history/fixups:fixup]"
done < <(git -C "$ROOT" log --format='%h %s' "$base..$head")

if ((${#errors[@]})); then
  echo "Fixups check FAILED:" >&2
  printf '  - %s\n' "${errors[@]}" >&2
  exit 1
fi

s=s; ((n == 1)) && s=
echo "Fixups check passed ($n commit$s of the pull request into main, none a fixup). [history/check:passed]"
exit 0
