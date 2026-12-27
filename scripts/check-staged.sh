#!/usr/bin/env bash
#
# Staged checks (docs/CONVENTIONS.md, "A commit runs the staged checks first"): in seconds, on what
# is staged, the checks that the gate before a push found late, so that a mistake costs a commit
# and not a gate run of minutes:
#   1. Comment width: scripts/check-comment-width.sh, on the staged tree against HEAD.
#   2. Manual: scripts/check-manual.sh, on the staged docs/manual/, where the change stages a file
#      there or the index of docs/adr/.
#   3. Module roles: each source file the change adds to a crate that ROLES of
#      crates/fleet-core/tests/dependency_direction.rs lists has its module named there, as the
#      test the_core_depends_on_no_adapter_and_no_technology asks. ROLES is read as staged.
# The pre-commit hook is pinned as nuc ships it (NUC-hooks-run-nuc §2), so a contributor runs
# this before a commit, as the README's Build, Test & Run section names it. nuc gate does not run
# it: before a push the index holds what is not pushed, and in CI it is empty. The gate runs every
# check whole. What is not staged is not read.
#
# Pure bash + git + awk. Usage:
#     scripts/check-staged.sh [--root <dir>]
# It reads the repository it lives in, as the checks do; --root names another, as its self-test
# does with each fixture. Exit code 0 when the staged change passes, 1 otherwise, and 2 on an
# argument it does not read or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
usage="scripts/check-staged.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
SCRIPTS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROLES_FILE="crates/fleet-core/tests/dependency_direction.rs"

if ! git -C "$ROOT" rev-parse -q --verify HEAD >/dev/null; then
  echo "Staged checks passed (no commit to compare the staged change with)."
  exit 0
fi
if git -C "$ROOT" diff --cached --quiet; then
  echo "Staged checks passed (nothing staged)."
  exit 0
fi

failed=0
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# 1. Comment width, on a commit of the staged tree that no branch names.
tree="$(git -C "$ROOT" write-tree)" || exit 2
staged="$(GIT_AUTHOR_NAME=staged GIT_AUTHOR_EMAIL=staged@localhost GIT_COMMITTER_NAME=staged \
  GIT_COMMITTER_EMAIL=staged@localhost git -C "$ROOT" commit-tree "$tree" -p HEAD -m staged)" \
  || exit 2
bash "$SCRIPTS/check-comment-width.sh" --root "$ROOT" HEAD "$staged" || failed=1

# 2. Manual, on the staged files alone.
if ! git -C "$ROOT" diff --cached --quiet -- docs/manual docs/adr/README.md; then
  mkdir -p "$work/tree"
  read -r -a paths < <(git -C "$ROOT" ls-tree --name-only "$tree" -- docs/manual docs/adr/README.md \
    | tr '\n' ' ')
  if ((${#paths[@]})); then
    git -C "$ROOT" archive "$tree" -- "${paths[@]}" | tar -x -C "$work/tree"
  fi
  bash "$SCRIPTS/check-manual.sh" --root "$work/tree" || failed=1
fi

# 3. Module roles: '<crate><TAB><module>' for each entry of ROLES as staged.
if git -C "$ROOT" cat-file -e ":$ROLES_FILE" 2>/dev/null; then
  roles="$(git -C "$ROOT" show ":$ROLES_FILE" | awk '
    /^const ROLES:/ { inside = 1; next }
    inside && /^\];/ { exit }
    inside && /^        "[a-z0-9-]+",$/ { krate = $0; gsub(/[ ",]/, "", krate); next }
    inside && match($0, /^ +\("[^"]*", /) {
      module = substr($0, RSTART, RLENGTH); sub(/^ +\("/, "", module); sub(/", $/, "", module)
      print krate "\t" module
    }
  ')"
  unnamed=()
  while IFS= read -r path; do
    [[ "$path" =~ ^crates/([^/]+)/src/(.+)\.rs$ ]] || continue
    krate="${BASH_REMATCH[1]}"
    grep -q "^$krate"$'\t' <<< "$roles" || continue
    IFS=/ read -r -a parts <<< "${BASH_REMATCH[2]}"
    [[ "${parts[-1]}" == mod || "${parts[-1]}" == lib ]] && unset 'parts[-1]'
    module="$(IFS=:; echo "${parts[*]}")"
    module="${module//:/::}"
    grep -qxF "$krate"$'\t'"$module" <<< "$roles" \
      || unnamed+=("$path: the module '$module' of $krate has no role in ROLES of $ROLES_FILE")
  done < <(git -C "$ROOT" diff --cached --name-only --diff-filter=AR)
  if ((${#unnamed[@]})); then
    echo "Module roles FAILED:" >&2
    printf '  - %s\n' "${unnamed[@]}" >&2
    failed=1
  fi
fi

if ((failed)); then
  echo "Staged checks FAILED." >&2
  exit 1
fi
echo "Staged checks passed."
exit 0
