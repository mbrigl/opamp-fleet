#!/usr/bin/env bash
#
# Self-test of the git hooks under .githooks/, the pinned shims of nuc: every refusal and every
# passage the table under "Git hooks" in CONTRIBUTING.md lists (NUC-main-only-via-pr §1, §4, §5,
# §6; NUC-checks-are-bash §6), its column "Without nuc" (NUC-hooks-run-nuc §7), and the refusal
# of a hook with a nuc older than nuc.toml requires (NUC-hooks-run-nuc §5).
#
# Each case builds a throwaway repository under a temporary directory with core.hooksPath pointing
# at this repository's .githooks/, runs a real 'git commit' or 'git push' in it — the push goes to
# a bare repository next to it — and asserts the exit code and, for a refused command, the key its
# refusal ends in, never its wording (NUC-hooks-run-nuc §6): a normalization moves the citations
# of the template's files, and nuc's messages keep theirs. The shims run 'nuc gate', which reads
# the 'run' lines of scripts/check-all.sh. A case ships its own runner whose lines name stub
# scripts, green or red, so the test decides what the hook finds; a needle that is no key is a
# stub's output or git's.
#
# The hooks hand their work to nuc, so the test needs a released nuc on the PATH no older than the
# minimum of this repository's nuc.toml, and refuses to run without it.
#
# Verifies: NUC-main-only-via-pr NUC-checks-are-bash NUC-hooks-run-nuc
# Inputs: .githooks/ scripts/lib/ scripts/check-all.sh nuc.toml .gitattributes
#
# Usage:
#     scripts/test-git-hooks.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
HOOKS="$ROOT/.githooks"

# The nuc the hooks hand their work to: on the PATH, and no older than nuc.toml's minimum.
minimum="$(sed -nE 's/^[[:space:]]*minimum[[:space:]]*=[[:space:]]*"([0-9]+\.[0-9]+\.[0-9]+)".*/\1/p' "$ROOT/nuc.toml" | head -n 1)"
[[ -n "$minimum" ]] || { echo "git hooks self-test: nuc.toml names no minimum '<X.Y.Z>'" >&2; exit 1; }
have="$(nuc --version 2>/dev/null | sed -nE 's/^nuc ([0-9]+\.[0-9]+\.[0-9]+).*/\1/p')"
if [[ -z "$have" ]] \
   || [[ "$(printf '%s\n%s\n' "$minimum" "$have" | sort -t. -k1,1n -k2,2n -k3,3n | head -n 1)" != "$minimum" ]]; then
  echo "git hooks self-test: needs nuc $minimum or later on the PATH, as nuc.toml requires, and found '${have:-none}' — install it from https://github.com/hivevm/nuc-tools/releases (NUC-hooks-run-nuc §6)" >&2
  exit 1
fi

# g <dir> <git args...> — git in the fixture with an identity, so that commits need no config.
# It refuses a path that is no fixture: a helper that printed git output with its path would
# otherwise hand this repository a relative path inside it.
g() {
  local dir="$1"; shift
  fixture "$dir"
  git -C "$dir" -c user.name=t -c user.email=t@example.invalid "$@"
}

# repo <name> — a fixture repository with one commit on main, the hooks and the Dev Container's
# merge settings enabled after that commit, and a bare remote 'origin' to push to. Prints its path.
# With a second argument 'unit', main carries the red self-test of 'unit' as well, committed
# before the hooks.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  g "$dir" commit -q --allow-empty -m init
  [[ "${2:-}" != unit ]] || unit "$dir" >/dev/null
  git -C "${dir:?}" config core.hooksPath "$HOOKS"
  git -C "${dir:?}" config merge.ff false
  git -C "${dir:?}" config pull.ff only
  git init -q --bare "$dir.git"
  git -C "${dir:?}" remote add origin "$dir.git"
  echo "$dir"
}

# runner <dir> — write the fixture's scripts/check-all.sh, the list 'nuc gate' reads: a 'run'
# line for each stub the fixture has, the documentation check under the label the shims name.
runner() {
  fixture "$1"
  {
    echo '#!/usr/bin/env bash'
    [[ ! -f "$1/scripts/check-docs.sh" ]] \
      || echo 'run "Documentation consistency" scripts/check-docs.sh'
    [[ ! -f "$1/scripts/check-suite.sh" ]] || echo 'run "Checks" scripts/check-suite.sh'
    [[ ! -f "$1/scripts/test-check-unit.sh" ]] \
      || echo 'run "Unit self-test" scripts/test-check-unit.sh'
  } > "$1/scripts/check-all.sh"
}

# checks <dir> <exit code> — give the fixture a check of the runner's list that exits as told.
checks() {
  fixture "$1"
  mkdir -p "$1/scripts"
  printf '#!/usr/bin/env bash\necho "check output for the test"\nexit %s\n' "$2" \
    > "$1/scripts/check-suite.sh"
  runner "$1"
}

# docs <dir> <exit code> — give the fixture a scripts/check-docs.sh that exits as told.
docs() {
  fixture "$1"
  mkdir -p "$1/scripts"
  printf '#!/usr/bin/env bash\necho "docs output for the test"\nexit %s\n' "$2" > "$1/scripts/check-docs.sh"
  runner "$1"
}

# unit <dir> — commit on main, before the hooks, a red self-test whose one input is a script of
# its own, both on the runner's list. 'nuc gate --changed' skips the self-test while a branch
# leaves that input alone, and runs it, red, once a branch changes it; without --changed it runs.
unit() {
  fixture "$1"
  mkdir -p "$1/scripts"
  printf '#!/usr/bin/env bash\nexit 0\n' > "$1/scripts/check-unit.sh"
  printf '#!/usr/bin/env bash\n# Inputs: scripts/check-unit.sh\necho "self-test output for the test"\nexit 1\n' \
    > "$1/scripts/test-check-unit.sh"
  runner "$1"
  g "$1" add scripts
  g "$1" commit -q -m unit
}

# expect <pass|refuse|warn|silent> <name> <dir> <needle> <git args...> — run the git command; a
# refused one must exit non-zero with the needle in its output, a passing one exit zero, one that
# warns exit zero with the needle, and a silent one exit zero without it. A needle '[<key>]' holds
# where a line of the output ends in it; any other needle holds anywhere in the output.
expect() {
  local want="$1" name="$2" dir="$3" needle="$4"
  shift 4
  local out rc found=0
  out="$(g "$dir" "$@" 2>&1)"; rc=$?
  if [[ "$needle" == \[*\] ]]; then
    [[ $'\n'"$out"$'\n' == *"$needle"$'\n'* ]] && found=1
  else
    [[ "$out" == *"$needle"* ]] && found=1
  fi
  if [[ "$want" == "pass" && $rc -eq 0 ]] \
     || [[ "$want" == "warn" && $rc -eq 0 && $found -eq 1 ]] \
     || [[ "$want" == "silent" && $rc -eq 0 && $found -eq 0 ]] \
     || [[ "$want" == "refuse" && $rc -ne 0 && $found -eq 1 ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected $want${needle:+ with \"$needle\"}, exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# --- cases ---------------------------------------------------------------------------------

d="$(repo on-main)"
expect refuse "a commit on main" "$d" "[hook/commit-on-main:main]" commit -q --allow-empty -m x
expect refuse "a push to the remote's main" "$d" "[hook/push-to-main:main]" push -q origin main
expect pass "a push of main to a branch of its own with no check script to run" "$d" "" push -q origin main:other

d="$(repo on-branch)"
git -C "${d:?}" switch -q -c feature
expect pass "a commit on a branch" "$d" "" commit -q --allow-empty -m x

d="$(repo red)"
git -C "${d:?}" switch -q -c feature
checks "$d" 1
expect refuse "a push while the checks are red" "$d" "[hook/push-checks:red]" push -q origin feature
expect refuse "the refusal shows the check output" "$d" "check output for the test" push -q origin feature
expect pass "a commit is not gated by the checks" "$d" "" commit -q --allow-empty -m x
docs "$d" 1
expect refuse "a commit on a branch while the documentation check is red" "$d" \
  "[hook/commit-docs:red]" \
  commit -q --allow-empty -m x
expect refuse "the commit refusal shows the documentation check's output" "$d" "docs output for the test" \
  commit -q --allow-empty -m x
docs "$d" 0 && expect pass "a commit while the documentation check is green" "$d" "" commit -q --allow-empty -m x

# A deletion sends nothing to check: it passes while the checks are red, and a push that sends a
# branch besides is checked as any other.
d="$(repo delete-red)"
git -C "${d:?}" switch -q -c feature
g "$d" push -q --no-verify origin main feature feature:other
checks "$d" 1
expect pass "a deletion of a branch while the checks are red" "$d" "" push -q origin --delete feature
expect refuse "a push of a branch while the checks are red, after a deletion passed" "$d" "[hook/push-checks:red]" push -q origin feature
expect refuse "a deletion together with a push of a branch is checked" "$d" "[hook/push-checks:red]" push -q origin :other feature
expect refuse "a deletion of the remote's main while the checks are red" "$d" "[hook/push-to-main:main]" push -q origin --delete main

d="$(repo green)"
git -C "${d:?}" switch -q -c feature
checks "$d" 0
expect pass "a push while the checks are green" "$d" "" push -q origin feature

# The push runs 'nuc gate --changed': a red self-test on main whose input the branch leaves alone
# is skipped, and it runs, red, once the branch changes that input.
d="$(repo changed unit)"
git -C "${d:?}" switch -q -c feature
checks "$d" 0
expect pass "the hook runs the checks with --changed, which skips a self-test the branch left alone" \
  "$d" "" push -q origin feature
echo "# changed" >> "$d/scripts/check-unit.sh"
expect refuse "a self-test whose input the branch changed runs, red" "$d" "self-test output for the test" \
  push -q origin feature

# A tree the checks passed on passes again without them: the committed check script reads its
# verdict from outside the tree, so the same tree can turn red. A rework that keeps the tree, an
# amend here, passes on the record; local changes, an untracked file, or a new tree run them.
d="$(repo green-tree)"
fixture "$d"
git -C "${d:?}" switch -q -c feature
mkdir -p "$d/scripts"
# shellcheck disable=SC2016  # the command substitution is the fixture script's, not this one's
printf '#!/usr/bin/env bash\necho "check output for the test"\nexit "$(cat "%s")"\n' "$work/verdict" \
  > "$d/scripts/check-suite.sh"
runner "$d"
g "$d" add scripts && g "$d" commit -q -m checks
echo 0 > "$work/verdict"
expect pass "a push of a clean tree while the checks are green" "$d" "" push -q origin feature
echo 1 > "$work/verdict"
g "$d" commit -q --amend -m regrouped
expect pass "a reworked branch on a tree that passed before, while the checks are red" "$d" "" \
  push -q --force origin feature
touch "$d/untracked"
expect refuse "the same tree with an untracked file is checked again" "$d" "[hook/push-checks:red]" \
  push -q --force origin feature
rm "$d/untracked"
echo x > "$d/new" && g "$d" add new && g "$d" commit -q -m new
expect refuse "a new tree is checked again" "$d" "[hook/push-checks:red]" push -q origin feature

# In a linked worktree git hands the hook GIT_DIR, and 'git -c' adds GIT_CONFIG_PARAMETERS. The
# checks build fixture repositories of their own; with either inherited, those land in the
# repository being pushed and carry its credentials. This check script does what a self-test
# does and fails on any variable that binds git to a repository.
d="$(repo worktree)"
git -C "${d:?}" worktree add -q "$work/worktree-linked" -b feature
mkdir -p "$work/worktree-linked/scripts"
cat > "$work/worktree-linked/scripts/check-suite.sh" <<EOF
#!/usr/bin/env bash
for v in \$(git rev-parse --local-env-vars); do
  [[ -v \$v ]] && { echo "leaked \$v"; exit 1; }
done
git init -q "$work/worktree-fixture" && git -C "$work/worktree-fixture" config hooktest.leak yes
EOF
runner "$work/worktree-linked"
expect pass "a push from a linked worktree hands the checks no git environment" \
  "$work/worktree-linked" "" push -q origin feature
check "a fixture the checks build in a linked worktree writes nothing into the pushed repository" \
  test -z "$(git -C "$d" config hooktest.leak)"

# The shared library of the self-tests guards the same: a self-test that sources it inherits no
# variable that binds git to a repository, and its fixture guard refuses any path but a fixture
# repository under the test's own directory, this repository's root included.
lib="$ROOT/scripts/lib/selftest.sh"
# shellcheck disable=SC2016 # expanded by the inner shell
leaked="$(GIT_DIR="$ROOT/.git" GIT_WORK_TREE="$ROOT" bash -c 'source "$1"; echo "${GIT_DIR-}${GIT_WORK_TREE-}"' _ "$lib")"
check "a self-test sourcing the library keeps neither GIT_DIR nor GIT_WORK_TREE" test -z "$leaked"
# The bash floor guards every other script, each check, sensor, and skill script, as the rule
# shell/bash-floor of scripts/check-shell.sh holds that each sources it or the library above.
# shellcheck disable=SC2016 # expanded by the inner shell
leaked="$(GIT_DIR="$ROOT/.git" GIT_WORK_TREE="$ROOT" GIT_INDEX_FILE="$ROOT/.git/index" bash -c 'source "$1"; echo "${GIT_DIR-}${GIT_WORK_TREE-}${GIT_INDEX_FILE-}"' _ "$ROOT/scripts/lib/bash.sh")"
check "a script sourcing the bash floor keeps no variable that binds git to a repository" \
  test -z "$leaked"
# '$outside' is shaped like a fixture but lies outside $work: it decides the clause on $work
# where '$ROOT' cannot, in a linked worktree, whose .git is a file.
outside="$(mktemp -d)"
# The library's trap removes $work only; this one removes $outside too, whatever ends the test.
trap 'rm -rf "$work" "$outside"' EXIT
mkdir -p "$outside/.git"
# A host whose git sets core.autocrlf=true, as Git for Windows does, checks a fixture out as it
# was written and warns of no line ending, and MSYS makes a fixture's 'ln -s' a native link.
printf '[core]\n\tautocrlf = true\n' > "$outside/crlf.gitconfig"
# shellcheck disable=SC2016 # expanded by the inner shell
crlf="$(GIT_CONFIG_GLOBAL="$outside/crlf.gitconfig" MSYS='' bash -c 'source "$1"; f="$work/f"
  git init -q "$f" && printf "a\n" > "$f/a" && git -C "$f" add a \
    && git -C "$f" -c user.name=f -c user.email=f@x commit -q -m a && rm "$f/a" \
    && git -C "$f" checkout -q -- a
  if printf "a\n" | cmp -s - "$f/a"; then echo LF; else od -c "$f/a"; fi
  echo "|$MSYS"' _ "$lib" 2>&1)"
check "a fixture under core.autocrlf=true is checked out with LF and no warning" \
  test "${crlf%%|*}" = $'LF\n'
[[ "${crlf%%|*}" == $'LF\n' ]] || printf '    %s\n' "${crlf%%|*}" >&2
check "a self-test asks MSYS for native symlinks, once" test "${crlf#*|}" = "winsymlinks:nativestrict"
# shellcheck disable=SC2016 # expanded by the inner shell
for target in '' '$ROOT' '$outside' '$work/plain' '$work/fixture' '$work/linked'; do
  out="$(outside="$outside" bash -c 'source "$1"; mkdir -p "$work/plain" "$work/fixture/.git" "$work/linked"; echo "gitdir: x" > "$work/linked/.git"; fixture "'"$target"'" && echo accepted' _ "$lib" 2>&1)"
  want="refused"; [[ "$target" == '$work/fixture' || "$target" == '$work/linked' ]] && want="accepted"
  if [[ ("$want" == "accepted" && "$out" == "accepted") || ("$want" == "refused" && "$out" == *"no fixture repository"*) ]]; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1)); echo "FAIL: the fixture guard on '$target' (expected $want): $out" >&2
  fi
done

# A helper whose git command failed prints git's output before its path. Run from inside a
# repository, the relative path that results lies in that repository. A helper refuses it rather
# than create it; g refuses it even where it exists, rather than act on the repository around it.
host="$work/host"
git init -q -b main "$host" && g "$host" commit -q --allow-empty -m host
bad=$'On branch feature\n'"$work/stray"
out="$(cd "$host" && docs "$bad" 0 2>&1)"
check "a helper refuses a path that git output put before a fixture's" \
  grep -q "no fixture repository" <<< "$out"
check "a helper's refused path creates nothing in the directory it was run from" \
  test "$(ls -A "$host")" = .git
out="$(cd "$host" && mkdir -p "$bad" && g "$bad" switch -q -c feature 2>&1)"
check "g refuses a path that git output put before a fixture's, where it exists" \
  grep -q "no fixture repository" <<< "$out"
check "g's refused path leaves the repository it was run from on its branch" \
  test "$(git -C "$host" branch --format='%(refname:short)')" = main

# A clone without the merge settings still commits and pushes; the push gates what a
# fast-forward brought past pre-merge-commit.
d="$(repo unconfigured)"
git -C "${d:?}" switch -q -c feature
git -C "${d:?}" config --unset merge.ff
git -C "${d:?}" config --unset pull.ff
expect pass "a commit in a clone without the merge settings" "$d" "" commit -q --allow-empty -m x
expect pass "a push from a clone without the merge settings" "$d" "" push -q origin feature

d="$(repo detached)"
git -C "${d:?}" checkout -q --detach
expect pass "a commit on a detached HEAD is not on main" "$d" "" commit -q --allow-empty -m x

# merging <name> <docs exit code> <checks exit code> [unit] — a fixture with documentation check
# and check output as told, a branch 'feature' one commit ahead of main that a fast-forward could
# take, and the branch 'topic' at main checked out; 'unit' as for repo.
merging() {
  local d
  d="$(repo "$1" "${4:-}")"
  docs "$d" "$2"
  checks "$d" "$3"
  git -C "${d:?}" switch -q -c feature
  echo feature > "$d/f"
  g "$d" add f
  g "$d" commit -q --no-verify -m feature
  git -C "${d:?}" switch -q -c topic main
  echo "$d"
}

# The hooks find the documentation check by its label on the runner's list: without it a commit
# runs no check, so this repository's runner keeps it.
check "the runner carries the label the hooks run the documentation check by" \
  grep -qxF 'run "Documentation consistency" scripts/check-docs.sh' "$ROOT/scripts/check-all.sh"
d="$(repo docs-unlabelled)"
git -C "${d:?}" switch -q -c feature
docs "$d" 1
sed 's/Documentation consistency/Docs/' "$d/scripts/check-all.sh" > "$d/scripts/new" \
  && mv "$d/scripts/new" "$d/scripts/check-all.sh"
expect pass "a commit where the runner's list lacks the label runs no documentation check" "$d" "" \
  commit -q --allow-empty -m x

d="$(merging merge-red 1 0)"
expect refuse "a merge into a branch while the documentation check is red" "$d" "[hook/merge-docs:red]" merge -q -m m feature

d="$(merging merge-red-output 1 0)"
expect refuse "the refusal shows the documentation check's output" "$d" "docs output for the test" merge -q -m m feature

d="$(merging merge-suite 0 1)"
expect pass "a clean merge is not gated by the rest of the checks" "$d" "" merge -q -m m feature

d="$(merging merge-ff 1 0)"
expect refuse "merge.ff false keeps a fast-forward from passing the hook" "$d" "[hook/merge-docs:red]" merge -q feature

d="$(merging merge-green 0 0)"
expect pass "a merge into a branch while the checks are green" "$d" "" merge -q -m m feature

d="$(merging merge-main 0 0)"
git -C "${d:?}" switch -q main
expect refuse "a merge on main, though the checks are green" "$d" "[hook/merge-on-main:main]" merge -q -m m feature

d="$(merging merge-feat 0 0)"
git -C "${d:?}" switch -q -c feat/x main
expect refuse "a merge on a feat/ branch, though the checks are green" "$d" \
  "[hook/merge-on-feat:feat]" merge -q -m m feature

d="$(merging merge-feat-ff 1 0)"
git -C "${d:?}" switch -q -c feat/x main
expect pass "a feat/ branch moves forward by a fast-forward, which runs no hook" "$d" "" merge -q --ff-only feature
check "the feat/ branch stands at the branch it took up" \
  test "$(git -C "$d" rev-parse feat/x)" = "$(git -C "$d" rev-parse feature)"

# conflict <name> <checks exit code> <branch> [unit] — a merge into the branch, created at main
# where it is missing, stopped on a conflict, resolved and staged, with a green documentation
# check; 'unit' as for repo.
conflict() {
  local d
  d="$(merging "$1" 0 "$2" "${4:-}")"
  fixture "$d"
  git -C "${d:?}" switch -q "$3" 2>/dev/null || git -C "${d:?}" switch -q -c "$3" main
  echo other > "$d/f"
  g "$d" add f
  g "$d" commit -q --no-verify -m other
  g "$d" merge -q -m m feature >/dev/null 2>&1
  echo resolved > "$d/f"
  g "$d" add f
  echo "$d"
}

d="$(conflict conflict-red 1 topic)"
expect refuse "concluding a conflicted merge while the checks are red" "$d" "[hook/merge-checks:red]" commit -q --no-edit

# The conclusion of a conflicted merge runs 'nuc gate --changed': the red self-test on main whose
# input the merge leaves alone is skipped, and the merge concludes; once the resolution changes
# that input, the self-test runs, red.
d="$(conflict conflict-changed 0 topic unit)"
expect pass "concluding a conflicted merge runs the checks with --changed" "$d" "" commit -q --no-edit
d="$(conflict conflict-changed-input 0 topic unit)"
echo "# changed" >> "$d/scripts/check-unit.sh"
g "$d" add scripts/check-unit.sh
expect refuse "concluding a conflicted merge that changes a self-test's input runs it, red" "$d" \
  "self-test output for the test" commit -q --no-edit

d="$(conflict conflict-green 0 topic)"
expect pass "concluding a conflicted merge while the checks are green" "$d" "" commit -q --no-edit

d="$(conflict conflict-feat 0 feat/x)"
expect refuse "concluding a conflicted merge on a feat/ branch, though the checks are green" "$d" \
  "[hook/concluded-merge-on-feat:feat]" commit -q --no-edit

d="$(conflict conflict-main 0 main)"
expect refuse "concluding a conflicted merge on main, though the checks are green" "$d" "[hook/commit-on-main:main]" commit -q --no-edit

# edit_index <index> <rule> <row> <after> — set the rule above the table, append the row to it,
# and set the line right below it.
edit_index() {
  awk -v rule="$2" -v row="$3" -v after="$4" '
    /^Rule:/ { print "Rule: " rule "."; next }
    /^After:/ { print row; print "After: " after "."; next }
    { print }
  ' "$1" > "$1.tmp" && mv "$1.tmp" "$1"
}

# indexed <name> <rule on feature> <rule on topic> <line below the table on topic> [driver] — a
# fixture whose ADR index holds a rule, a row, and a line right below the table, with the
# repository's .gitattributes and green checks; 'feature' and 'topic' each append a row and set the
# rule as told, and topic the line below. The merge driver is configured as CONTRIBUTING.md says,
# unless the fifth argument is 'none'.
indexed() {
  local d index
  d="$(merging "$1" 0 0)"
  fixture "$d"
  index="$d/docs/adr/README.md"
  [[ "${5:-}" == none ]] \
    || git -C "${d:?}" config merge.adr-index.driver "$HOOKS/merge-adr-index %O %A %B %S %X %Y"
  cp "$ROOT/.gitattributes" "$d/.gitattributes"
  mkdir -p "$d/docs/adr"
  git -C "${d:?}" switch -q main
  printf 'Rule: one.\n\n| ADR |\n|-----|\n| [0001](0001-a.md) |\nAfter: one.\n' > "$index"
  g "$d" add -A
  g "$d" commit -q --no-verify -m index
  git -C "${d:?}" switch -q feature
  g "$d" merge -q --no-verify -m main main
  edit_index "$index" "$2" "| [0002](0002-b.md) |" one
  g "$d" commit -q --no-verify -am row
  git -C "${d:?}" switch -q -C topic main
  edit_index "$index" "$3" "| [0003](0003-c.md) |" "$4"
  g "$d" commit -q --no-verify -am row
  echo "$d"
}

# rows <dir> — the rule, the rows, and the line below the table after the merge, on one line.
rows() {
  grep -E '^(\| \[|Rule:|After:)' "$1/docs/adr/README.md" | tr '\n' ' '
}

d="$(indexed index-rows one one one)"
expect pass "the driver keeps the rows both sides appended to the index" "$d" "" merge -q -m m feature
check "both rows stand in the index after the merge" \
  test "$(rows "$d")" = "Rule: one. | [0001](0001-a.md) | | [0003](0003-c.md) | | [0002](0002-b.md) | After: one. "

d="$(indexed index-prose-one two one one)"
expect pass "the driver takes a rule one side changed" "$d" "" merge -q -m m feature
check "the rule one side changed stands once" \
  test "$(rows "$d")" = "Rule: two. | [0001](0001-a.md) | | [0003](0003-c.md) | | [0002](0002-b.md) | After: one. "

d="$(indexed index-prose-both two three one)"
expect refuse "the driver stops on a rule both sides changed" "$d" "CONFLICT (content): Merge conflict in docs/adr/README.md" merge -q -m m feature
check "the conflict is marked in the index" grep -q '^<<<<<<< HEAD' "$d/docs/adr/README.md"

d="$(indexed index-prose-adjacent one one two)"
expect refuse "the driver stops on a line changed right below a row the other side appended" "$d" "CONFLICT (content): Merge conflict in docs/adr/README.md" merge -q -m m feature

d="$(indexed index-no-driver one one one none)"
expect refuse "without the driver configured the index merges as text" "$d" "CONFLICT (content): Merge conflict in docs/adr/README.md" merge -q -m m feature

# fixups <name> <branch> <subject> — a fixture with the nuc.toml of this repository and green
# checks, on the branch, one commit with that subject past the main its remote has.
fixups() {
  local d
  d="$(repo "$1")"
  cp "$ROOT/nuc.toml" "$d/nuc.toml"
  checks "$d" 0
  g "$d" add -A
  g "$d" commit -q --no-verify -m checks
  g "$d" push -q --no-verify origin main
  [[ "$2" == main ]] || git -C "${d:?}" switch -q -c "$2"
  g "$d" -c core.hooksPath=/dev/null commit -q --allow-empty -m "$3"
  echo "$d"
}

for word in fixup squash amend; do
  d="$(fixups "push-$word" fix/x "$word! init")"
  expect refuse "a push of a branch bound for main with a $word commit" "$d" "[hook/push-fixups:fixup]" \
    push -q origin fix/x
done
d="$(fixups push-fixup-plain fix/x "fix: a fixup! in the subject")"
expect pass "a push of a branch bound for main without a fixup" "$d" "" push -q origin fix/x
d="$(fixups push-fixup-on-main main "fixup! init")"
g "$d" push -q --no-verify origin main
git -C "${d:?}" switch -q -c fix/x
g "$d" commit -q --no-verify --allow-empty -m work
expect pass "a push of a branch whose only fixup origin/main holds already" "$d" "" push -q origin fix/x
d="$(fixups push-fixup-feat feat/x "fixup! init")"
expect pass "a push of a fixup on a feat/ branch" "$d" "" push -q origin feat/x
d="$(fixups push-fixup-ticket ticket/x/01-y "fixup! init")"
expect pass "a push of a fixup on a ticket/ branch" "$d" "" push -q origin ticket/x/01-y

# moves <name> — a fixture whose remote has main, fetched as origin/main, and a branch 'ahead'
# one commit past main that the remote does not have, with main checked out.
moves() {
  local d
  d="$(repo "$1")"
  g "$d" push -q --no-verify origin main
  g "$d" fetch -q origin
  git -C "${d:?}" switch -q -c ahead
  echo ahead > "$d/a"
  g "$d" add a
  g "$d" commit -q -m ahead
  git -C "${d:?}" switch -q main
  echo "$d"
}

d="$(moves moves)"
expect refuse "a fast-forward of main to a local branch" "$d" "[hook/main-moves:main]" merge -q --ff-only ahead
g "$d" restore --source=HEAD --staged --worktree .
expect pass "a refused fast-forward leaves main where it was" "$d" "" diff --quiet origin/main main
expect pass "the documented restore takes the index and the working tree back" "$d" "" diff --quiet HEAD
check "the documented restore removes the file the refused fast-forward brought" test ! -e "$d/a"
expect refuse "a commit on main that skips pre-commit" "$d" "[hook/main-moves:main]" commit -q --no-verify --allow-empty -m x
expect refuse "a cherry-pick onto main" "$d" "[hook/main-moves:main]" cherry-pick ahead
g "$d" cherry-pick --abort >/dev/null 2>&1
expect refuse "a reset of main to a local branch" "$d" "[hook/main-moves:main]" reset -q --hard ahead
expect refuse "an update of main by its ref" "$d" "[hook/main-moves:main]" update-ref refs/heads/main ahead
git -C "${d:?}" switch -q ahead
expect pass "a commit on another branch is no move of main" "$d" "" commit -q --allow-empty -m on-ahead
expect refuse "git branch -f of main from another branch" "$d" "[hook/main-moves:main]" branch -f main ahead
# Pushed by path, the remote's main moves while origin/main stays behind, as when another clone
# moved it; the fetch then moves origin/main and main in one transaction.
g "$d" push -q --no-verify "$d.git" ahead:main
expect pass "a fetch that moves main with origin/main" "$d" "" fetch -q origin main:main
git -C "${d:?}" switch -q main
expect pass "main takes up the remote's main" "$d" "" merge -q --ff-only origin/main
expect pass "main is reset to the remote's main" "$d" "" reset -q --hard origin/main
expect refuse "a deletion of the remote's main" "$d" "[hook/push-to-main:main]" push -q origin --delete main

# A clone whose main is ahead of the remote's, as one that took up these hooks with unpushed work.
d="$(moves ahead-of-remote)"
g "$d" -c core.hooksPath=/dev/null commit -q --allow-empty -m unpushed
expect pass "pack-refs writes main where it already is" "$d" "" pack-refs --all
expect pass "a reset of main to where it is moves nothing" "$d" "" reset -q --hard HEAD
expect refuse "main ahead still moves no further" "$d" "[hook/main-moves:main]" commit -q --no-verify --allow-empty -m more
expect pass "the commits of a main ahead move to a branch" "$d" "" switch -q -c feat/kept main
expect pass "main is taken back to the remote's main" "$d" "" branch -f main origin/main
check "the branch keeps the commit the main ahead had" \
  test "$(git -C "$d" log -1 --format=%s feat/kept)" = unpushed
d="$(moves delete-main)"
git -C "${d:?}" switch -q ahead
expect pass "a deletion of the local main" "$d" "" branch -q -D main

d="$(repo no-remote-main)"
expect pass "without origin/main nothing is decided" "$d" "" commit -q --no-verify --allow-empty -m x

# --- without nuc (NUC-hooks-run-nuc §7), and with a nuc too old (§5) ----------------------

# no_nuc — a PATH that finds every command of this one but nuc: each directory that holds a nuc is
# replaced by one of links to its other commands.
no_nuc() {
  local dir path="" i=0 f
  IFS=: read -r -a dirs <<< "$PATH"
  for dir in "${dirs[@]}"; do
    if [[ -n "$dir" && -e "$dir/nuc" ]]; then
      i=$((i + 1))
      mkdir -p "$work/no-nuc-$i"
      for f in "$dir"/*; do
        [[ "${f##*/}" == nuc || "${f##*/}" == nuc.exe ]] || ln -s "$f" "$work/no-nuc-$i/" 2>/dev/null
      done
      dir="$work/no-nuc-$i"
    fi
    path="${path:+$path:}$dir"
  done
  echo "$path"
}
bare_path="$(no_nuc)"
# shellcheck disable=SC2016 # expanded by the inner shell
check "the PATH without nuc finds no nuc" bash -c '! PATH="$1" command -v nuc' _ "$bare_path"
# shellcheck disable=SC2016 # expanded by the inner shell
check "the PATH without nuc finds git" bash -c 'PATH="$1" command -v git >/dev/null' _ "$bare_path"

# Without nuc a hook refuses what reaches main, and passes the rest with a warning in its key. The
# checks of these fixtures are red, so a pass also holds that no check ran.
d="$(repo no-nuc)"
PATH="$bare_path" expect refuse "a commit on main without nuc" "$d" "[shim/pre-commit:absent-main]" \
  commit -q --allow-empty -m x
check "the refusal without nuc names where to install it" \
  grep -qF "https://github.com/hivevm/nuc-tools/releases" \
  <<< "$(PATH="$bare_path" g "$d" commit -q --allow-empty -m x 2>&1)"
PATH="$bare_path" expect refuse "a push to the remote's main without nuc" "$d" \
  "[shim/pre-push:absent-main]" push -q origin main
g "$d" push -q --no-verify origin main
git -C "${d:?}" switch -q -c feature
checks "$d" 1
docs "$d" 1
PATH="$bare_path" expect warn "a commit on a branch without nuc" "$d" "[shim/pre-commit:absent]" \
  commit -q --allow-empty -m x
check "the warning without nuc names where to install it" \
  grep -qF "https://github.com/hivevm/nuc-tools/releases" \
  <<< "$(PATH="$bare_path" g "$d" commit -q --allow-empty -m x 2>&1)"
PATH="$bare_path" expect silent "a commit without nuc runs no check" "$d" "output for the test" \
  commit -q --allow-empty -m x
PATH="$bare_path" expect refuse "a push of a branch to the remote's main without nuc" "$d" \
  "[shim/pre-push:absent-main]" push -q origin feature:main
PATH="$bare_path" expect refuse "a push of main among other refs without nuc" "$d" \
  "[shim/pre-push:absent-main]" push -q origin feature feature:main feature:other
PATH="$bare_path" expect refuse "a deletion of the remote's main without nuc" "$d" \
  "[shim/pre-push:absent-main]" push -q origin :main
PATH="$bare_path" expect silent "a push without nuc runs no check" "$d" "output for the test" \
  push -q origin feature:checked
PATH="$bare_path" expect warn "a push of a branch without nuc" "$d" "[shim/pre-push:absent]" \
  push -q origin feature
PATH="$bare_path" expect silent "a ref update without nuc passes without a warning" "$d" "[shim/" \
  update-ref refs/heads/other HEAD
PATH="$bare_path" expect silent "a move of the local main without nuc passes without a warning" "$d" \
  "[shim/" branch -f main feature

d="$(merging no-nuc-merge 1 1)"
PATH="$bare_path" expect warn "a merge on a branch without nuc" "$d" "[shim/pre-merge-commit:absent]" \
  merge -q -m m feature
d="$(merging no-nuc-merge-silent 1 1)"
PATH="$bare_path" expect silent "a merge without nuc runs no check" "$d" "output for the test" \
  merge -q -m m feature
d="$(merging no-nuc-merge-main 0 0)"
git -C "${d:?}" switch -q main
PATH="$bare_path" expect refuse "a merge on main without nuc" "$d" "[shim/pre-merge-commit:absent-main]" \
  merge -q -m m feature

# What nuc refuses off main passes without it, with the warning alone.
d="$(merging no-nuc-merge-feat 1 1)"
git -C "${d:?}" switch -q -c feat/x main
PATH="$bare_path" expect warn "a merge on a feat/ branch without nuc" "$d" \
  "[shim/pre-merge-commit:absent]" merge -q -m m feature
d="$(merging no-nuc-merge-detached 1 1)"
git -C "${d:?}" switch -q --detach main
PATH="$bare_path" expect warn "a merge on a detached HEAD without nuc" "$d" \
  "[shim/pre-merge-commit:absent]" merge -q -m m feature
PATH="$bare_path" expect warn "a commit on a detached HEAD without nuc" "$d" "[shim/pre-commit:absent]" \
  commit -q --allow-empty -m x
for branch in topic feat/x; do
  d="$(conflict "no-nuc-conflict-${branch%%/*}" 1 "$branch")"
  PATH="$bare_path" expect warn "concluding a conflicted merge on $branch without nuc" "$d" \
    "[shim/pre-commit:absent]" commit -q --no-edit
done
d="$(fixups no-nuc-fixup fix/x "fixup! init")"
PATH="$bare_path" expect warn "a push of a fixup without nuc" "$d" "[shim/pre-push:absent]" \
  push -q origin fix/x
PATH="$bare_path" expect warn "a push that only deletes a branch without nuc" "$d" \
  "[shim/pre-push:absent]" push -q origin :fix/x

# Without nuc the ADR index merges as text, with a warning: a merge text takes passes, and one it
# does not stops on a conflict.
d="$(indexed no-nuc-index one one one)"
PATH="$bare_path" expect refuse "a merge of the ADR index without nuc that text cannot take" "$d" \
  "[shim/merge-adr-index:absent]" merge -q -m m feature
check "the conflict without nuc is marked in the index" \
  grep -q '^<<<<<<< ' "$d/docs/adr/README.md"
d="$(merging no-nuc-index-text 0 0)"
git -C "${d:?}" config merge.adr-index.driver "$HOOKS/merge-adr-index %O %A %B %S %X %Y"
git -C "${d:?}" switch -q main
cp "$ROOT/.gitattributes" "$d/.gitattributes"
mkdir -p "$d/docs/adr"
printf 'First.\n1\n2\n3\n4\n5\nLast.\n' > "$d/docs/adr/README.md"
g "$d" add -A
g "$d" commit -q --no-verify -m index
git -C "${d:?}" switch -q -C feature main
sed 's/First/Feature/' "$d/docs/adr/README.md" > "$d/index.new" && mv "$d/index.new" "$d/docs/adr/README.md"
g "$d" commit -q --no-verify -am first
git -C "${d:?}" switch -q -C topic main
sed 's/Last/Topic/' "$d/docs/adr/README.md" > "$d/index.new" && mv "$d/index.new" "$d/docs/adr/README.md"
g "$d" commit -q --no-verify -am last
PATH="$bare_path" expect warn "a merge of the ADR index without nuc that text takes" "$d" \
  "[shim/merge-adr-index:absent]" merge -q -m m feature
check "the index holds both sides after the merge as text" \
  test "$(sed -n '1p;$p' "$d/docs/adr/README.md" | tr '\n' ' ')" = "Feature. Topic. "

# A nuc older than the minimum of the tree's nuc.toml refuses in its key and names where to update.
d="$(repo too-old)"
git -C "${d:?}" switch -q -c feature
printf 'minimum = "999.0.0"\n' > "$d/nuc.toml"
expect refuse "a commit with a nuc older than nuc.toml's minimum" "$d" "[config/toml:old]" \
  commit -q --allow-empty -m x
check "the refusal of a nuc too old names where to update it" \
  grep -qF "https://github.com/hivevm/nuc-tools/releases" \
  <<< "$(g "$d" commit -q --allow-empty -m x 2>&1)"
expect refuse "a push with a nuc older than nuc.toml's minimum" "$d" "[config/toml:old]" \
  push -q origin feature

# --- summary -------------------------------------------------------------------------------

summary "git hooks self-test"
